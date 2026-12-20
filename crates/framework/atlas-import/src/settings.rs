//! Per-asset import settings: a small `.atl` document next to the source file.

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, to_text, Document, Limits, StableId};
use atlas_reflect::Value;

use crate::errors::BAD_SETTINGS;
use crate::sampler::{TextureSampler, FILTERS, WRAPS};

const DOC_TYPE: &str = "import"; // fixed: the document type of a settings document
const VERSION: u32 = 1; // fixed: the schema version of the settings
const MAX_BYTES: usize = 64 << 10; // fixed: a settings document is small; refuse more before parsing
const MAX_SIDE: u32 = 65_536; // fixed: far above any file the PNG reader accepts
const DEFAULT_MAX_SIDE: u32 = 8192; // fixed: a generous texture side that still bounds memory
const MAX_UNIT_SCALE: f64 = 1.0e6; // fixed: a factor beyond a million is a typo, not a unit
const MAX_ANISOTROPY: u8 = 16; // fixed: the WebGPU maximum

/// How the colour channels are to be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourSpace {
    /// Colour data (albedo, UI): stored non-linearly.
    Srgb,
    /// Data (normals, masks): the numbers mean what they say.
    Linear,
}

/// Settings of one asset.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportSettings {
    /// The stable identifier of the asset, once it is registered.
    pub id: Option<StableId>,
    /// Colour space of the pixels.
    pub colour_space: ColourSpace,
    /// Longest side accepted, in pixels: the hard safety cap; a larger picture is refused
    /// (`ATL-IMPORT-0003`) before it is decoded.
    pub max_side: u32,
    /// Longest side kept, in pixels: a larger picture is halved with the mip filter until it
    /// fits (so the result may be up to half of it). 0 keeps the size; the renderer still
    /// clamps to the device limit when it uploads.
    pub max_size: u32,
    /// How the texture is sampled (a glTF texture's own sampler takes precedence).
    pub sampler: TextureSampler,
    /// Models: the factor that turns the lengths of the file into the engine unit, the metre.
    /// glTF is metres and right-handed Y-up, the same convention as the engine, so 1 changes
    /// nothing and no axis conversion exists; a model authored in centimetres uses 0.01.
    pub unit_scale: f64,
    /// Sounds: what is done to the samples, and how a run holds them.
    #[cfg(feature = "audio")]
    pub sound: atlas_audio::SoundSettings,
}

impl Default for ImportSettings {
    fn default() -> Self {
        Self {
            id: None,
            colour_space: ColourSpace::Srgb,
            max_side: DEFAULT_MAX_SIDE,
            max_size: 0,
            sampler: TextureSampler::default(),
            unit_scale: 1.0,
            #[cfg(feature = "audio")]
            sound: atlas_audio::SoundSettings::default(),
        }
    }
}

pub(crate) fn invalid(file: &str, reason: impl std::fmt::Display) -> AtlasError {
    err!(BAD_SETTINGS, file = file, reason = reason)
}

impl ImportSettings {
    /// Reads a settings document.
    ///
    /// # Errors
    /// `ATL-IMPORT-0005`, or an error of the format for text that is not a document.
    pub fn parse(file: &str, text: &str) -> Result<Self> {
        let limits = Limits {
            max_bytes: MAX_BYTES,
            ..Limits::default()
        };
        let document = parse(file, text, &limits)?;
        if document.header.doc_type != DOC_TYPE {
            return Err(invalid(
                file,
                format!(
                    "the document type is `{}`, not `{DOC_TYPE}`",
                    document.header.doc_type
                ),
            ));
        }
        document.expect_version(file, VERSION)?;
        let Value::Struct(fields) = &document.value else {
            return Err(invalid(file, "the content must be a struct"));
        };
        let mut settings = Self::default();
        for (key, value) in fields {
            match (key.as_str(), value) {
                ("id", Value::Str(text)) => {
                    settings.id = Some(StableId::parse(text).map_err(|e| invalid(file, e))?);
                }
                ("colour_space", Value::Str(text)) => {
                    settings.colour_space = match text.as_str() {
                        "srgb" => ColourSpace::Srgb,
                        "linear" => ColourSpace::Linear,
                        other => {
                            return Err(invalid(
                                file,
                                format!("colour_space is `{other}`, expected `srgb` or `linear`"),
                            ))
                        }
                    };
                }
                ("max_side", Value::Int(n)) if *n > 0 => {
                    settings.max_side = u32::try_from(*n).unwrap_or(u32::MAX);
                }
                ("max_side", Value::UInt(n)) => {
                    settings.max_side = u32::try_from(*n).unwrap_or(u32::MAX);
                }
                ("max_size", Value::Int(n)) if *n >= 0 => {
                    settings.max_size = u32::try_from(*n).unwrap_or(u32::MAX);
                }
                ("max_size", Value::UInt(n)) => {
                    settings.max_size = u32::try_from(*n).unwrap_or(u32::MAX);
                }
                ("sampler", Value::Struct(sampler)) => {
                    settings.sampler = parse_sampler(file, sampler)?;
                }
                #[cfg(feature = "audio")]
                ("sound", Value::Struct(sound)) => {
                    settings.sound = crate::sound_text::parse_sound(file, sound)?;
                }
                #[cfg(feature = "audio")]
                ("sound", _) => return Err(invalid(file, "`sound` must be a struct")),
                ("unit_scale", Value::Float(n)) => settings.unit_scale = *n,
                ("unit_scale", Value::Int(n)) => settings.unit_scale = *n as f64,
                ("unit_scale", Value::UInt(n)) => settings.unit_scale = *n as f64,
                ("id" | "colour_space" | "max_side" | "max_size" | "sampler" | "unit_scale", _) => {
                    return Err(invalid(
                        file,
                        format!("`{key}` has the wrong kind of value"),
                    ));
                }
                _ => return Err(invalid(file, format!("unknown key `{key}`"))),
            }
        }
        settings.check(file)?;
        Ok(settings)
    }

    fn check(&self, file: &str) -> Result<()> {
        if !(1..=MAX_SIDE).contains(&self.max_side) {
            return Err(invalid(
                file,
                format!("max_side must be between 1 and {MAX_SIDE}"),
            ));
        }
        if self.max_size > MAX_SIDE {
            return Err(invalid(
                file,
                format!("max_size must be between 0 and {MAX_SIDE}"),
            ));
        }
        if self.sampler.filter_name().is_none() {
            return Err(invalid(
                file,
                "the sampler filters have no preset name (trilinear, bilinear or nearest)",
            ));
        }
        if !(1..=MAX_ANISOTROPY).contains(&self.sampler.anisotropy) {
            return Err(invalid(
                file,
                format!("sampler.anisotropy must be between 1 and {MAX_ANISOTROPY}"),
            ));
        }
        if !(self.unit_scale > 0.0 && self.unit_scale <= MAX_UNIT_SCALE) {
            return Err(invalid(
                file,
                format!("unit_scale must be above 0 and at most {MAX_UNIT_SCALE}"),
            ));
        }
        #[cfg(feature = "audio")]
        if let Some(reason) = self.sound.problem() {
            return Err(invalid(file, format!("in `sound`, {reason}")));
        }
        Ok(())
    }

    /// The canonical text.
    ///
    /// # Errors
    /// `ATL-IMPORT-0005` if a field is not valid.
    pub fn to_text(&self) -> Result<String> {
        self.check("(settings)")?;
        let mut fields = Vec::new();
        if let Some(id) = &self.id {
            fields.push(("id".to_owned(), Value::Str(id.as_str().to_owned())));
        }
        let space = match self.colour_space {
            ColourSpace::Srgb => "srgb",
            ColourSpace::Linear => "linear",
        };
        fields.push(("colour_space".to_owned(), Value::Str(space.to_owned())));
        fields.push(("max_side".to_owned(), Value::UInt(u64::from(self.max_side))));
        if self.max_size != 0 {
            fields.push(("max_size".to_owned(), Value::UInt(u64::from(self.max_size))));
        }
        if self.sampler != TextureSampler::default() {
            fields.push(("sampler".to_owned(), sampler_value(self.sampler)));
        }
        if self.unit_scale.to_bits() != 1.0_f64.to_bits() {
            fields.push(("unit_scale".to_owned(), Value::Float(self.unit_scale)));
        }
        #[cfg(feature = "audio")]
        if self.sound != atlas_audio::SoundSettings::default() {
            fields.push((
                "sound".to_owned(),
                crate::sound_text::sound_value(&self.sound),
            ));
        }
        to_text(&Document::new(DOC_TYPE, VERSION, Value::Struct(fields)))
    }
}

fn name_of<T: Copy + PartialEq>(table: &[(&'static str, T)], value: T) -> &'static str {
    table
        .iter()
        .find(|(_, v)| *v == value)
        .map_or("", |(name, _)| *name)
}

fn sampler_value(sampler: TextureSampler) -> Value {
    let filter = sampler.filter_name().unwrap_or("trilinear");
    let mut fields = vec![("filter".to_owned(), Value::Str(filter.to_owned()))];
    for (key, wrap) in [("wrap_u", sampler.wrap_u), ("wrap_v", sampler.wrap_v)] {
        fields.push((key.to_owned(), Value::Str(name_of(&WRAPS, wrap).to_owned())));
    }
    fields.push((
        "anisotropy".to_owned(),
        Value::UInt(u64::from(sampler.anisotropy)),
    ));
    Value::Struct(fields)
}

/// The `sampler` struct: `filter`, `wrap_u`, `wrap_v` and `anisotropy`, each optional.
fn parse_sampler(file: &str, fields: &[(String, Value)]) -> Result<TextureSampler> {
    let mut sampler = TextureSampler::default();
    let choose = |key: &str, text: &str, names: &[&str]| {
        invalid(
            file,
            format!(
                "sampler.{key} is `{text}`, expected one of {}",
                names.join(", ")
            ),
        )
    };
    for (key, value) in fields {
        match (key.as_str(), value) {
            ("filter", Value::Str(text)) => {
                let (_, texel, mip) = FILTERS
                    .iter()
                    .find(|(name, _, _)| name == text)
                    .ok_or_else(|| choose(key, text, &FILTERS.map(|f| f.0)))?;
                (sampler.mag, sampler.min, sampler.mip) = (*texel, *texel, *mip);
            }
            ("wrap_u" | "wrap_v", Value::Str(text)) => {
                let (_, wrap) = WRAPS
                    .iter()
                    .find(|(name, _)| name == text)
                    .ok_or_else(|| choose(key, text, &WRAPS.map(|w| w.0)))?;
                if key == "wrap_u" {
                    sampler.wrap_u = *wrap;
                } else {
                    sampler.wrap_v = *wrap;
                }
            }
            ("anisotropy", Value::Int(n)) => {
                sampler.anisotropy = u8::try_from(*n).unwrap_or(0);
            }
            ("anisotropy", Value::UInt(n)) => {
                sampler.anisotropy = u8::try_from(*n).unwrap_or(0);
            }
            ("filter" | "wrap_u" | "wrap_v" | "anisotropy", _) => {
                return Err(invalid(
                    file,
                    format!("`sampler.{key}` has the wrong kind of value"),
                ));
            }
            _ => return Err(invalid(file, format!("unknown key `sampler.{key}`"))),
        }
    }
    Ok(sampler)
}
