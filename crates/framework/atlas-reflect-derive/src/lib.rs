//! `#[derive(Reflect)]` for Atlas reflection: implements `atlas_reflect::Reflect` and
//! `atlas_reflect::Describe` for a struct with named fields or an enum.
//!
//! A struct gets exactly the code the hand-written `reflect!` macro generates (same values,
//! same `visit` stream, same messages, same field type names), plus the field metadata of
//! `#[reflect(..)]` attributes and doc comments. An enum is a unit variant as `Str(name)` and a
//! data variant as a one-field struct `{ Variant: payload }` whose payload is a list (tuple
//! variant) or a struct (named fields).
//!
//! Field attributes: `default = <expr>` (a value of the field's type), `range = <min>..=<max>`,
//! `step = <expr>` (the change of one editor step), `unit = "<text>"`, `hidden`, `advanced`.
//! Doc comments become the `doc` text of the type, of each variant and of each field.
//!
//! Not supported yet (each is a compile error naming it): generic types, tuple and unit structs,
//! unions.

use proc_macro::TokenStream;
use proc_macro2::{Delimiter, Spacing, TokenStream as Tokens, TokenTree};
use quote::{format_ident, quote, ToTokens};
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::{
    Attribute, Data, DeriveInput, Error, Expr, ExprLit, ExprRange, Fields, Ident, Lit, LitStr,
    Meta, RangeLimits, Type,
};

mod enums;

/// Implements `Reflect` and `Describe` (see the crate documentation).
#[proc_macro_derive(Reflect, attributes(reflect))]
pub fn derive_reflect(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as DeriveInput);
    expand(&input)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

fn expand(input: &DeriveInput) -> syn::Result<Tokens> {
    if !input.generics.params.is_empty() {
        return Err(Error::new(
            input.generics.span(),
            "derive(Reflect) does not support generic types yet",
        ));
    }
    let doc = doc_tokens(&input.attrs);
    match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(named) => {
                let fields = named
                    .named
                    .iter()
                    .map(Field::parse)
                    .collect::<syn::Result<Vec<_>>>()?;
                Ok(expand_struct(&input.ident, &doc, &fields))
            }
            _ => Err(Error::new(
                input.ident.span(),
                "derive(Reflect) needs a struct with named fields; tuple and unit structs are not supported yet",
            )),
        },
        Data::Enum(data) => enums::expand(&input.ident, &doc, data),
        Data::Union(_) => Err(Error::new(
            input.ident.span(),
            "derive(Reflect) does not support unions",
        )),
    }
}

/// A field with its parsed attributes.
pub(crate) struct Field {
    /// Name as reflected (`"0"`, `"1"`, .. for a tuple variant).
    pub name: String,
    /// The field's identifier in a struct or named variant.
    pub ident: Option<Ident>,
    pub ty: Type,
    info: Tokens,
}

impl Field {
    fn parse(field: &syn::Field) -> syn::Result<Self> {
        let name = field
            .ident
            .as_ref()
            .map(|ident| ident.unraw().to_string())
            .unwrap_or_default();
        Self::with_name(field, name)
    }

    /// A field of a tuple variant, named by its position.
    pub(crate) fn positional(field: &syn::Field, index: usize) -> syn::Result<Self> {
        Self::with_name(field, index.to_string())
    }

    fn with_name(field: &syn::Field, name: String) -> syn::Result<Self> {
        let ty = field.ty.clone();
        let info = field_info(&name, &ty, &field.attrs)?;
        Ok(Self {
            name,
            ident: field.ident.clone(),
            ty,
            info,
        })
    }

    /// The `FieldInfo` expression of this field.
    pub(crate) fn info(&self) -> &Tokens {
        &self.info
    }
}

/// `Some("doc text")` from the doc comments, or `None`.
pub(crate) fn doc_tokens(attrs: &[Attribute]) -> Tokens {
    let lines: Vec<String> = attrs
        .iter()
        .filter(|attr| attr.path().is_ident("doc"))
        .filter_map(|attr| match &attr.meta {
            Meta::NameValue(pair) => match &pair.value {
                Expr::Lit(ExprLit {
                    lit: Lit::Str(text),
                    ..
                }) => Some(text.value()),
                _ => None,
            },
            _ => None,
        })
        .map(|line| {
            line.strip_prefix(' ')
                .unwrap_or(&line)
                .trim_end()
                .to_owned()
        })
        .collect();
    if lines.is_empty() {
        quote!(::core::option::Option::None)
    } else {
        let text = lines.join("\n");
        quote!(::core::option::Option::Some(#text))
    }
}

/// The `FieldInfo` of a field: name, type name as `reflect!` writes it, and metadata.
fn field_info(name: &str, ty: &Type, attrs: &[Attribute]) -> syn::Result<Tokens> {
    let mut default = quote!(::core::option::Option::None);
    let mut range = quote!(::core::option::Option::None);
    let mut step = quote!(::core::option::Option::None);
    let mut unit = quote!(::core::option::Option::None);
    let mut hidden = false;
    let mut advanced = false;
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("reflect")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("default") {
                let expr: Expr = meta.value()?.parse()?;
                default = quote!(::core::option::Option::Some(
                    ::atlas_reflect::Reflect::to_value(&{
                        let value: #ty = #expr;
                        value
                    })
                ));
            } else if meta.path.is_ident("range") {
                let expr: Expr = meta.value()?.parse()?;
                let (min, max) = range_bounds(&expr)?;
                range = quote!(::core::option::Option::Some(::atlas_reflect::FieldRange {
                    min: (#min) as f64,
                    max: (#max) as f64,
                }));
            } else if meta.path.is_ident("step") {
                let expr: Expr = meta.value()?.parse()?;
                step = quote!(::core::option::Option::Some((#expr) as f64));
            } else if meta.path.is_ident("unit") {
                let text: LitStr = meta.value()?.parse()?;
                unit = quote!(::core::option::Option::Some(#text));
            } else if meta.path.is_ident("hidden") {
                hidden = true;
            } else if meta.path.is_ident("advanced") {
                advanced = true;
            } else {
                return Err(meta.error(
                    "unknown reflect attribute; expected default, range, step, unit, hidden or advanced",
                ));
            }
            Ok(())
        })?;
    }
    let doc = doc_tokens(attrs);
    let type_name = type_name(ty);
    Ok(quote!(::atlas_reflect::FieldInfo {
        name: #name,
        type_name: #type_name,
        doc: #doc,
        default: #default,
        range: #range,
        step: #step,
        unit: #unit,
        hidden: #hidden,
        advanced: #advanced,
    }))
}

/// The type as `stringify!` prints a `ty` fragment in `reflect!` (`Vec<u32>`, `super::Inner`,
/// `&'a mut T`, `[u8; 4]`, `(f64, f64)`), so derived and hand-written types hash alike.
fn type_name(ty: &Type) -> String {
    let mut out = String::new();
    print_tokens(ty.to_token_stream(), &mut out);
    out
}

fn print_tokens(tokens: Tokens, out: &mut String) {
    let mut previous_word = false;
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Group(group) => {
                let (open, close) = match group.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::None => ("", ""),
                };
                if previous_word && open == "{" {
                    out.push(' ');
                }
                out.push_str(open);
                print_tokens(group.stream(), out);
                out.push_str(close);
                previous_word = false;
            }
            TokenTree::Punct(punct) => {
                let mut op = punct.as_char().to_string();
                let mut spacing = punct.spacing();
                while spacing == Spacing::Joint && op != "'" {
                    let Some(TokenTree::Punct(next)) = tokens.peek() else {
                        break;
                    };
                    op.push(next.as_char());
                    spacing = next.spacing();
                    tokens.next();
                }
                match op.as_str() {
                    "'" => {
                        if previous_word {
                            out.push(' ');
                        }
                        out.push('\'');
                        if let Some(TokenTree::Ident(name)) = tokens.next() {
                            out.push_str(&name.to_string());
                        }
                        previous_word = true;
                        continue;
                    }
                    "," | ";" => {
                        out.push_str(&op);
                        out.push(' ');
                    }
                    "=" | "+" | "->" => {
                        out.push(' ');
                        out.push_str(&op);
                        out.push(' ');
                    }
                    _ => out.push_str(&op),
                }
                previous_word = false;
            }
            TokenTree::Ident(_) | TokenTree::Literal(_) => {
                if previous_word {
                    out.push(' ');
                }
                out.push_str(&token.to_string());
                previous_word = true;
            }
        }
    }
}

/// The two ends of `min..=max`.
fn range_bounds(expr: &Expr) -> syn::Result<(&Expr, &Expr)> {
    if let Expr::Range(ExprRange {
        start: Some(start),
        limits: RangeLimits::Closed(_),
        end: Some(end),
        ..
    }) = expr
    {
        Ok((start, end))
    } else {
        Err(Error::new(expr.span(), "expected a range `min..=max`"))
    }
}

/// The `Describe` impl shared by structs and enums.
pub(crate) fn describe(name: &Ident, doc: &Tokens, fields: &Tokens, variants: &Tokens) -> Tokens {
    let text = name.unraw().to_string();
    quote! {
        #[automatically_derived]
        impl ::atlas_reflect::Describe for #name {
            #[allow(clippy::cast_lossless, clippy::cast_precision_loss, clippy::unnecessary_cast)]
            fn type_info() -> ::atlas_reflect::TypeInfo {
                ::atlas_reflect::TypeInfo {
                    name: #text,
                    doc: #doc,
                    fields: ::std::vec![#fields],
                    variants: ::std::vec![#variants],
                }
            }
        }
    }
}

/// How the numbers of a struct with the fields `idents` are reached by their place: one by one,
/// and in a loop over a column.
fn expand_leaves(idents: &[Ident]) -> Tokens {
    let count = idents.len();
    let (places, places_mut, places_leaf) = (0..count, 0..count, 0..count);
    quote! {
        fn bits(&self, path: &[usize]) -> ::core::option::Option<u64> {
            let (place, rest) = path.split_first()?;
            match *place {
                #(#places => ::atlas_reflect::Reflect::bits(&self.#idents, rest),)*
                _ => ::core::option::Option::None,
            }
        }

        fn set_bits(&mut self, path: &[usize], bits: u64) -> bool {
            let ::core::option::Option::Some((place, rest)) = path.split_first() else {
                return false;
            };
            match *place {
                #(#places_mut => ::atlas_reflect::Reflect::set_bits(&mut self.#idents, rest, bits),)*
                _ => false,
            }
        }

        #[inline]
        fn at_leaf<C, L: ::atlas_reflect::private::LeafLoop<C>>(
            path: &[usize],
            get: impl ::core::ops::Fn(&C) -> &Self + ::core::marker::Copy,
            get_mut: impl ::core::ops::Fn(&mut C) -> &mut Self + ::core::marker::Copy,
            run: L,
        ) -> L::Out {
            let (place, rest) = match path.split_first() {
                ::core::option::Option::Some((place, rest)) => (*place, rest),
                ::core::option::Option::None => (usize::MAX, path),
            };
            match place {
                #(#places_leaf => ::atlas_reflect::private::at_leaf_of(
                    rest,
                    move |row| &get(row).#idents,
                    move |row| &mut get_mut(row).#idents,
                    run,
                ),)*
                _ => run.run(|_| ::core::option::Option::None, |_, _| ::core::option::Option::None),
            }
        }
    }
}

fn expand_struct(name: &Ident, doc: &Tokens, fields: &[Field]) -> Tokens {
    let text = name.unraw().to_string();
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    let idents: Vec<Ident> = fields
        .iter()
        .map(|f| f.ident.clone().unwrap_or_else(|| format_ident!("_")))
        .collect();
    let count = fields.len();
    let infos = fields.iter().map(Field::info);
    let describe = describe(name, doc, &quote!(#(#infos),*), &quote!());
    let leaves = expand_leaves(&idents);
    quote! {
        #[automatically_derived]
        impl ::atlas_reflect::Reflect for #name {
            fn to_value(&self) -> ::atlas_reflect::Value {
                ::atlas_reflect::Value::Struct(::std::vec![
                    #((#names.to_string(), ::atlas_reflect::Reflect::to_value(&self.#idents))),*
                ])
            }

            fn visit(&self, sink: &mut dyn ::atlas_reflect::ValueSink) {
                sink.begin_struct(#count);
                #(
                    sink.field_name(#names);
                    ::atlas_reflect::Reflect::visit(&self.#idents, sink);
                )*
            }

            fn apply(
                &mut self,
                value: &::atlas_reflect::Value,
            ) -> ::atlas_reflect::private::Result<()> {
                let ::atlas_reflect::Value::Struct(fields) = value else {
                    return ::core::result::Result::Err(::atlas_reflect::private::AtlasError::InvalidArgument(format!(
                        "expected a struct for {}, got {value:?}",
                        #text
                    )));
                };
                let known: &[&str] = &[#(#names),*];
                for (name, _) in fields {
                    if !known.contains(&name.as_str()) {
                        return ::core::result::Result::Err(::atlas_reflect::private::AtlasError::NotFound(format!(
                            "{} has no field `{name}`",
                            #text
                        )));
                    }
                }
                for (name, field_value) in fields {
                    match name.as_str() {
                        #(#names => ::atlas_reflect::Reflect::apply(&mut self.#idents, field_value)?,)*
                        _ => {}
                    }
                }
                ::core::result::Result::Ok(())
            }

            fn field(&self, name: &str) -> ::core::option::Option<&dyn ::atlas_reflect::Reflect> {
                match name {
                    #(#names => ::core::option::Option::Some(&self.#idents),)*
                    _ => ::core::option::Option::None,
                }
            }

            fn field_mut(&mut self, name: &str) -> ::core::option::Option<&mut dyn ::atlas_reflect::Reflect> {
                match name {
                    #(#names => ::core::option::Option::Some(&mut self.#idents),)*
                    _ => ::core::option::Option::None,
                }
            }

            fn place(&self, name: &str) -> ::core::option::Option<usize> {
                let names: &[&str] = &[#(#names),*];
                names.iter().position(|field| *field == name)
            }

            #leaves

            fn as_any(&self) -> &dyn ::std::any::Any {
                self
            }

            fn as_any_mut(&mut self) -> &mut dyn ::std::any::Any {
                self
            }
        }

        #describe
    }
}

#[cfg(test)]
mod tests {
    /// What `reflect!` stores: `stringify!` of a `ty` fragment.
    macro_rules! printed {
        ($($ty:ty),+) => { [$((stringify!($ty), stringify!($ty))),+] };
    }

    #[test]
    fn type_names_match_stringify_of_a_type_fragment() {
        for (source, expected) in printed!(
            f64,
            Vec<u32>,
            Option<String>,
            super::Inner,
            ::std::vec::Vec<Vec<u8>>,
            [u8; 4],
            [f64],
            (f64, bool),
            (),
            &'static str,
            &mut u8,
            Box<dyn Fn(u8) -> u8 + Send>,
            std::collections::BTreeMap<String, Vec<(u8, u16)>>
        ) {
            let ty: syn::Type = syn::parse_str(source).unwrap();
            assert_eq!(super::type_name(&ty), expected, "{source}");
        }
    }
}
