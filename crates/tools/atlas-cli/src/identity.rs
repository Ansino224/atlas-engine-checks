//! The identity of an exported executable (EXP-D, build-system design section 6.2): its icon, its
//! version information, its manifest and its subsystem, from the preset's `identity` with the
//! project's name as the default.

use std::path::Path;

use atlas_assets::{Project, ProjectLimits, ProjectPath};
use atlas_core::{err, Result};
use atlas_project::{BuildProfile, GameVersion, Preset};

use crate::errors::BAD_ICON;
use crate::icon::{app_icon_resources, icon_resources, read_icon};
use crate::pe_edit::{edit, Subsystem};
use crate::pe_resources::{self, Id, Resource, GROUP_ICON, MANIFEST, VERSION};

/// The language of the resources: English (United States), the code page of UTF-16.
pub(crate) const LANGUAGE: u16 = 0x0409; // fixed: the language every program carries
const CODE_PAGE: u16 = 1200; // fixed: UTF-16
/// The same two as the name of the table of texts.
const TEXTS: &str = "040904B0"; // fixed: LANGUAGE and CODE_PAGE
/// The version of a game that says none.
pub(crate) const DEFAULT_VERSION: &str = "0.1.0"; // fixed: a project document has no version
/// The largest icon file.
const MAX_ICON_BYTES: u64 = 8 << 20; // fixed: a picture of 1024 by 1024 pixels without compression is 4 MiB

/// The manifest of an exported executable: no elevation, the DPI of each monitor, UTF-8, paths over
/// 260 characters (where Windows allows them) and the controls of the current Windows look.
pub const MANIFEST_TEXT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
</assembly>
"#; // fixed: the manifest of the design (EXP-D)

/// What the version information says (of a game, or of an engine executable: `engine_identity`).
pub(crate) struct Identity<'a> {
    /// The file name of the executable.
    pub(crate) file: &'a str,
    /// The internal name: the project, or the file without `.exe`.
    pub(crate) name: &'a str,
    /// Who publishes it.
    pub(crate) company: Option<&'a str>,
    /// The copyright line.
    pub(crate) copyright: Option<&'a str>,
    /// The name as a person reads it.
    pub(crate) product: &'a str,
    /// The version as written (`ProductVersion`).
    pub(crate) version: &'a str,
    /// The text of `FileVersion`: the version itself for a game, the four numbers for the engine.
    pub(crate) file_version: &'a str,
    /// The four numbers.
    pub(crate) parts: [u16; 4],
}

/// The executable `bytes` as the file `file` of the game `name` of the project in `dir`: the last
/// change of an export before a signature.
///
/// # Errors
/// `ATL-EXPORT-0013` when the executable cannot be edited; `ATL-EXPORT-0014` for an icon that
/// cannot be used.
pub fn identify(
    dir: &Path,
    name: &str,
    file: &str,
    preset: &Preset,
    bytes: &[u8],
) -> Result<Vec<u8>> {
    let chosen = &preset.identity;
    let version = chosen.version.as_ref().map(ToString::to_string);
    let version = version.as_deref().unwrap_or(DEFAULT_VERSION);
    let identity = Identity {
        file,
        name,
        company: chosen.company.as_deref(),
        copyright: chosen.copyright.as_deref(),
        product: chosen.product.as_deref().unwrap_or(name),
        version,
        file_version: version,
        parts: chosen
            .version
            .as_ref()
            .map_or([0, 1, 0, 0], GameVersion::parts),
    };
    let resource = |kind: u16, bytes: Vec<u8>| Resource {
        kind: Id::Number(kind),
        name: Id::Number(1),
        language: LANGUAGE,
        bytes,
    };
    let mut resources = vec![
        resource(VERSION, version_information(&identity)),
        resource(MANIFEST, MANIFEST_TEXT.as_bytes().to_vec()),
    ];
    // A native game may have its own icon: without one in the preset it stays.
    let own_icon = || {
        pe_resources::read(bytes)
            .is_some_and(|own| own.iter().any(|r| r.kind == Id::Number(GROUP_ICON)))
    };
    if let Some(path) = &chosen.icon {
        resources.extend(icon_resources(&project_icon(dir, path)?)?);
    } else if !own_icon() {
        resources.extend(app_icon_resources()?);
    }
    let subsystem = match preset.profile {
        BuildProfile::Debug => Subsystem::Console,
        BuildProfile::Profiling | BuildProfile::Release => Subsystem::Window,
    };
    edit(bytes, subsystem, &resources)
}

/// The icon `path` of the project in `dir`.
fn project_icon(dir: &Path, path: &str) -> Result<atlas_image::Image> {
    let read = || -> Result<Vec<u8>> {
        let project = Project::open(dir)?.with_limits(ProjectLimits {
            max_file_bytes: MAX_ICON_BYTES,
            ..ProjectLimits::default()
        });
        project.read_bytes(&ProjectPath::new(path)?)
    };
    let bytes = read().map_err(|e| err!(BAD_ICON, path = path, reason = e))?;
    read_icon(path, &bytes)
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// One block of version information: its key, a text value (or the bytes of another) and the
/// blocks inside, each on a boundary of 4.
fn block(key: &str, text: bool, value: &[u8], inside: &[Vec<u8>]) -> Vec<u8> {
    let pad = |out: &mut Vec<u8>| out.resize(out.len().next_multiple_of(4), 0);
    let mut out = vec![0; 2];
    let units = if text { value.len() / 2 } else { value.len() };
    out.extend(u16::try_from(units).unwrap_or(u16::MAX).to_le_bytes());
    out.extend(u16::from(text).to_le_bytes());
    out.extend(utf16(key));
    if !value.is_empty() {
        pad(&mut out);
        out.extend_from_slice(value);
    }
    for block in inside {
        pad(&mut out);
        out.extend_from_slice(block);
    }
    let length = u16::try_from(out.len()).unwrap_or(u16::MAX);
    out[..2].copy_from_slice(&length.to_le_bytes());
    out
}

/// The version information of `identity`.
pub(crate) fn version_information(identity: &Identity<'_>) -> Vec<u8> {
    let half = |high: u16, low: u16| u32::from(high) << 16 | u32::from(low);
    let [a, b, c, d] = identity.parts;
    let (high, low) = (half(a, b), half(c, d));
    // The signature and the version of the block, the file and the product, the mask of the flags
    // (none is set), Windows NT, a program, and no date.
    let fixed = [
        0xfeef_04bd,
        0x0001_0000,
        high,
        low,
        high,
        low,
        0x3f,
        0,
        0x0004_0004,
        1,
        0,
        0,
        0,
    ];
    let fixed: Vec<u8> = fixed.into_iter().flat_map(u32::to_le_bytes).collect();
    let texts: Vec<Vec<u8>> = [
        ("CompanyName", identity.company),
        ("FileDescription", Some(identity.product)),
        ("FileVersion", Some(identity.file_version)),
        ("InternalName", Some(identity.name)),
        ("LegalCopyright", identity.copyright),
        ("OriginalFilename", Some(identity.file)),
        ("ProductName", Some(identity.product)),
        ("ProductVersion", Some(identity.version)),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some(block(key, true, &utf16(value?), &[])))
    .collect();
    let table = block(TEXTS, true, &[], &texts);
    let language = [LANGUAGE.to_le_bytes(), CODE_PAGE.to_le_bytes()].concat();
    block(
        "VS_VERSION_INFO",
        false,
        &fixed,
        &[
            block("StringFileInfo", true, &[], &[table]),
            block(
                "VarFileInfo",
                true,
                &[],
                &[block("Translation", false, &language, &[])],
            ),
        ],
    )
}

/// A block of version information read back.
struct Block<'a> {
    key: String,
    value: &'a [u8],
    inside: &'a [u8],
    length: usize,
}

/// The text of UTF-16 `bytes` up to its zero, and the bytes it takes with it.
fn text_of(bytes: &[u8]) -> Option<(String, usize)> {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|u| u16::from_le_bytes([u[0], u[1]]))
        .collect();
    let end = units.iter().position(|u| *u == 0)?;
    Some((String::from_utf16_lossy(&units[..end]), end * 2 + 2))
}

fn read_block(bytes: &[u8]) -> Option<Block<'_>> {
    let half = |at: usize| {
        Some(usize::from(u16::from_le_bytes(
            bytes.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    let (length, units, text) = (half(0)?, half(2)?, half(4)? == 1);
    let whole = bytes.get(..length)?;
    let (key, taken) = text_of(whole.get(6..)?)?;
    let at = (6 + taken).next_multiple_of(4);
    let size = if text { units * 2 } else { units };
    let value = if size == 0 {
        &[]
    } else {
        whole.get(at..at + size)?
    };
    let inside = whole
        .get((at + size).next_multiple_of(4)..)
        .unwrap_or_default();
    Some(Block {
        key,
        value,
        inside,
        length,
    })
}

/// The blocks of `bytes`, one after the other.
fn blocks(mut bytes: &[u8]) -> Option<Vec<Block<'_>>> {
    let mut out = Vec::new();
    while !bytes.is_empty() {
        let block = read_block(bytes)?;
        let next = block.length.next_multiple_of(4);
        bytes = bytes.get(next..).unwrap_or_default();
        out.push(block);
    }
    Some(out)
}

/// The texts of the version information `bytes` (a resource of the kind
/// [`VERSION`]), in their order; `None` when they are damaged.
#[must_use]
pub fn version_texts(bytes: &[u8]) -> Option<Vec<(String, String)>> {
    let root = read_block(bytes)?;
    let mut out = Vec::new();
    for info in blocks(root.inside)? {
        if info.key != "StringFileInfo" {
            continue;
        }
        for table in blocks(info.inside)? {
            for text in blocks(table.inside)? {
                out.push((text.key, text_of(text.value)?.0));
            }
        }
    }
    Some(out)
}

#[cfg(test)]
#[path = "identity_tests.rs"]
mod tests;
