//! `#[derive(Reflect)]` for enums.
//!
//! Values: a unit variant is `Str("Variant")`; a data variant is `Struct([("Variant",
//! payload)])` with a `List` payload for a tuple variant and a `Struct` payload for named fields.
//! `apply` with the active named variant patches the named fields in place; any other variant
//! starts from the `Default` of each field (so the fields of data variants need `Default`) and
//! is assigned only when every field applied.

use proc_macro2::TokenStream as Tokens;
use quote::{format_ident, quote};
use syn::ext::IdentExt;
use syn::{DataEnum, Error, Fields, Ident};

use crate::{describe, doc_tokens, Field};

enum Shape {
    Unit,
    Tuple,
    Struct,
}

struct Variant {
    ident: Ident,
    name: String,
    shape: Shape,
    fields: Vec<Field>,
    doc: Tokens,
}

impl Variant {
    /// Bindings `__r0`, `__r1`, .. for the fields.
    fn bindings(&self) -> Vec<Ident> {
        (0..self.fields.len())
            .map(|i| format_ident!("__r{}", i))
            .collect()
    }

    /// The pattern that binds every field to its `__r` name.
    fn pattern(&self) -> Tokens {
        let ident = &self.ident;
        let bindings = self.bindings();
        match self.shape {
            Shape::Unit => quote!(Self::#ident),
            Shape::Tuple => quote!(Self::#ident(#(#bindings),*)),
            Shape::Struct => {
                let idents = self.fields.iter().map(|f| &f.ident);
                quote!(Self::#ident { #(#idents: #bindings),* })
            }
        }
    }

    /// The pattern that binds only field `index`, as `__r`.
    fn pattern_one(&self, index: usize) -> Tokens {
        let ident = &self.ident;
        match self.shape {
            Shape::Unit => quote!(Self::#ident),
            Shape::Tuple => {
                let slots =
                    (0..self.fields.len()).map(
                        |i| {
                            if i == index {
                                quote!(__r)
                            } else {
                                quote!(_)
                            }
                        },
                    );
                quote!(Self::#ident(#(#slots),*))
            }
            Shape::Struct => {
                let field = &self.fields[index].ident;
                quote!(Self::#ident { #field: __r, .. })
            }
        }
    }
}

pub(crate) fn expand(name: &Ident, doc: &Tokens, data: &DataEnum) -> syn::Result<Tokens> {
    if data.variants.is_empty() {
        return Err(Error::new(
            name.span(),
            "derive(Reflect) needs at least one variant",
        ));
    }
    let mut variants = Vec::new();
    for variant in &data.variants {
        let (shape, fields) = match &variant.fields {
            Fields::Unit => (Shape::Unit, Vec::new()),
            Fields::Unnamed(unnamed) => (
                Shape::Tuple,
                unnamed
                    .unnamed
                    .iter()
                    .enumerate()
                    .map(|(i, f)| Field::positional(f, i))
                    .collect::<syn::Result<Vec<_>>>()?,
            ),
            Fields::Named(named) => (
                Shape::Struct,
                named
                    .named
                    .iter()
                    .map(Field::parse)
                    .collect::<syn::Result<Vec<_>>>()?,
            ),
        };
        variants.push(Variant {
            ident: variant.ident.clone(),
            name: variant.ident.unraw().to_string(),
            shape,
            fields,
            doc: doc_tokens(&variant.attrs),
        });
    }
    let text = name.unraw().to_string();
    let to_value = variants.iter().map(to_value_arm);
    let apply = variants.iter().map(|v| apply_arm(&text, v));
    let lookups = lookup_fns(&variants);
    let infos = variants.iter().map(variant_info);
    let describe = describe(name, doc, &quote!(), &quote!(#(#infos),*));
    Ok(quote! {
        #[automatically_derived]
        impl ::atlas_reflect::Reflect for #name {
            fn to_value(&self) -> ::atlas_reflect::Value {
                match self {
                    #(#to_value)*
                }
            }

            fn apply(
                &mut self,
                value: &::atlas_reflect::Value,
            ) -> ::atlas_reflect::private::Result<()> {
                let (__variant, __payload) = match value {
                    ::atlas_reflect::Value::Str(variant) => (variant.as_str(), ::core::option::Option::None),
                    ::atlas_reflect::Value::Struct(fields) if fields.len() == 1 => {
                        (fields[0].0.as_str(), ::core::option::Option::Some(&fields[0].1))
                    }
                    other => {
                        return ::core::result::Result::Err(::atlas_reflect::private::AtlasError::InvalidArgument(format!(
                            "expected a variant of {}, got {other:?}",
                            #text
                        )));
                    }
                };
                match __variant {
                    #(#apply)*
                    other => ::core::result::Result::Err(::atlas_reflect::private::AtlasError::NotFound(format!(
                        "{} has no variant `{other}`",
                        #text
                    ))),
                }
            }

            #lookups

            fn as_any(&self) -> &dyn ::std::any::Any {
                self
            }

            fn as_any_mut(&mut self) -> &mut dyn ::std::any::Any {
                self
            }
        }

        #describe
    })
}

fn to_value_arm(variant: &Variant) -> Tokens {
    let pattern = variant.pattern();
    let name = &variant.name;
    let bindings = variant.bindings();
    let names = variant.fields.iter().map(|f| f.name.as_str());
    let payload = match variant.shape {
        Shape::Unit => return quote!(#pattern => ::atlas_reflect::Value::Str(#name.to_string()),),
        Shape::Tuple => quote!(::atlas_reflect::Value::List(::std::vec![
            #(::atlas_reflect::Reflect::to_value(#bindings)),*
        ])),
        Shape::Struct => quote!(::atlas_reflect::Value::Struct(::std::vec![
            #((#names.to_string(), ::atlas_reflect::Reflect::to_value(#bindings))),*
        ])),
    };
    quote!(#pattern => ::atlas_reflect::Value::Struct(::std::vec![(#name.to_string(), #payload)]),)
}

fn apply_arm(type_name: &str, variant: &Variant) -> Tokens {
    let name = &variant.name;
    let full = format!("{type_name}::{name}");
    let ident = &variant.ident;
    let bindings = variant.bindings();
    let types: Vec<_> = variant.fields.iter().map(|f| &f.ty).collect();
    let pattern = variant.pattern();
    let mismatch = |expected: &str| {
        let text = format!("expected {expected} for {full}, got {{:?}}");
        quote!(::core::result::Result::Err(
            ::atlas_reflect::private::AtlasError::InvalidArgument(format!(#text, value))
        ))
    };
    match variant.shape {
        Shape::Unit => {
            let refuse = mismatch("the variant name alone");
            quote!(#name => match __payload {
                ::core::option::Option::None => {
                    *self = Self::#ident;
                    ::core::result::Result::Ok(())
                }
                ::core::option::Option::Some(_) => #refuse,
            },)
        }
        Shape::Tuple => {
            let count = variant.fields.len();
            let refuse = mismatch(&format!("a list of {count}"));
            let indices = 0..count;
            quote!(#name => {
                let ::core::option::Option::Some(::atlas_reflect::Value::List(__items)) = __payload else {
                    return #refuse;
                };
                if __items.len() != #count {
                    return #refuse;
                }
                #(
                    let mut #bindings: #types = ::core::default::Default::default();
                    ::atlas_reflect::Reflect::apply(&mut #bindings, &__items[#indices])?;
                )*
                *self = #pattern;
                ::core::result::Result::Ok(())
            },)
        }
        Shape::Struct => {
            let refuse = mismatch("a struct");
            let names: Vec<&str> = variant.fields.iter().map(|f| f.name.as_str()).collect();
            quote!(#name => {
                let ::core::option::Option::Some(::atlas_reflect::Value::Struct(__fields)) = __payload else {
                    return #refuse;
                };
                let known: &[&str] = &[#(#names),*];
                for (field, _) in __fields {
                    if !known.contains(&field.as_str()) {
                        return ::core::result::Result::Err(::atlas_reflect::private::AtlasError::NotFound(format!(
                            "{} has no field `{field}`",
                            #full
                        )));
                    }
                }
                if let #pattern = self {
                    for (field, field_value) in __fields {
                        match field.as_str() {
                            #(#names => ::atlas_reflect::Reflect::apply(#bindings, field_value)?,)*
                            _ => {}
                        }
                    }
                    return ::core::result::Result::Ok(());
                }
                #(let mut #bindings: #types = ::core::default::Default::default();)*
                for (field, field_value) in __fields {
                    match field.as_str() {
                        #(#names => ::atlas_reflect::Reflect::apply(&mut #bindings, field_value)?,)*
                        _ => {}
                    }
                }
                *self = #pattern;
                ::core::result::Result::Ok(())
            },)
        }
    }
}

/// `field`/`field_mut` over named variants and `index`/`index_mut` over tuple variants, when
/// the enum has any.
fn lookup_fns(variants: &[Variant]) -> Tokens {
    let mut by_name = Vec::new();
    let mut by_index = Vec::new();
    for variant in variants {
        for (i, field) in variant.fields.iter().enumerate() {
            let pattern = variant.pattern_one(i);
            let key = match variant.shape {
                Shape::Struct => {
                    let name = &field.name;
                    quote!(#name)
                }
                Shape::Tuple => quote!(#i),
                Shape::Unit => continue,
            };
            let arms = (
                quote!((#pattern, #key) => ::core::option::Option::Some(__r as &dyn ::atlas_reflect::Reflect),),
                quote!((#pattern, #key) => ::core::option::Option::Some(__r as &mut dyn ::atlas_reflect::Reflect),),
            );
            if matches!(variant.shape, Shape::Struct) {
                by_name.push(arms);
            } else {
                by_index.push(arms);
            }
        }
    }
    let (name_ref, name_mut): (Vec<_>, Vec<_>) = by_name.into_iter().unzip();
    let (index_ref, index_mut): (Vec<_>, Vec<_>) = by_index.into_iter().unzip();
    let mut out = Tokens::new();
    if !name_ref.is_empty() {
        out.extend(quote! {
            fn field(&self, name: &str) -> ::core::option::Option<&dyn ::atlas_reflect::Reflect> {
                match (self, name) {
                    #(#name_ref)*
                    _ => ::core::option::Option::None,
                }
            }

            fn field_mut(&mut self, name: &str) -> ::core::option::Option<&mut dyn ::atlas_reflect::Reflect> {
                match (self, name) {
                    #(#name_mut)*
                    _ => ::core::option::Option::None,
                }
            }
        });
    }
    if !index_ref.is_empty() {
        out.extend(quote! {
            fn index(&self, index: usize) -> ::core::option::Option<&dyn ::atlas_reflect::Reflect> {
                match (self, index) {
                    #(#index_ref)*
                    _ => ::core::option::Option::None,
                }
            }

            fn index_mut(&mut self, index: usize) -> ::core::option::Option<&mut dyn ::atlas_reflect::Reflect> {
                match (self, index) {
                    #(#index_mut)*
                    _ => ::core::option::Option::None,
                }
            }
        });
    }
    out
}

fn variant_info(variant: &Variant) -> Tokens {
    let name = &variant.name;
    let doc = &variant.doc;
    let kind = match variant.shape {
        Shape::Unit => quote!(Unit),
        Shape::Tuple => quote!(Tuple),
        Shape::Struct => quote!(Struct),
    };
    let fields = variant.fields.iter().map(Field::info);
    quote!(::atlas_reflect::VariantInfo {
        name: #name,
        doc: #doc,
        kind: ::atlas_reflect::VariantKind::#kind,
        fields: ::std::vec![#(#fields),*],
    })
}
