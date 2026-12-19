//! Error registry for the `L10N` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    LOCALE_INVALID = "L10N", 1, Usage, Error, "`{text}` is not a locale: {reason}", "Write a language of two lowercase letters, optionally followed by a dash and a region of two uppercase letters, such as `en` or `es-MX`.";
    LOCALE_UNSUPPORTED = "L10N", 2, Usage, Error, "The locale `{locale}` is not supported; the supported languages are {supported}", "Use `en` or `es`, with or without a region, such as `es-MX`.";
    MISSING_KEY = "L10N", 3, Content, Warning, "No text for `{key}` in `{locale}` or in its fallback chain", "Add the key to the catalogue of the locale, or to the catalogue of `en`, the source language; the key itself is shown until then.";
    TABLE_INVALID = "L10N", 4, Content, Error, "The catalogue `{file}` is invalid: {reason}", "A catalogue is the header //! atlas catalogue 1 and one struct with locale (a text) and messages (a list of key with text, or key with other and an optional one).";
    DUPLICATE_KEY = "L10N", 5, Content, Error, "Key `{key}` is defined twice in the catalogue of `{locale}`", "Keep one definition per key; each key appears once in each catalogue.";
    BAD_PLACEHOLDER = "L10N", 6, Content, Error, "Bad placeholder in `{text}`: {reason}", "Write a placeholder as a name of letters, digits and underscores in single braces, and write a literal brace twice.";
    MISSING_ARGUMENT = "L10N", 7, Usage, Error, "`{key}` needs the argument `{name}`, which was not given", "Pass every placeholder name of the message as an argument; names are case-sensitive.";
}
