//! Jar-level operations: detection, patching (plain authlib or server bundler), inspection.

use crate::classfile::{ClassFile, Cp};
use crate::errors::UserError;
use crate::patch::{self, Change, HOOK_ENTRY, JarInfo, Options, Routes, SESSION_CLASSES, USER_API_INTERFACE};
use anyhow::{Context as _, Result};
use sha2::Digest;
use std::fs::File;
use std::io::{Cursor, Read, Seek, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const BUNDLER_LIST: &str = "META-INF/libraries.list";
const BUNDLER_VERSIONS: &str = "META-INF/versions.list";
const BUNDLER_DIR: &str = "META-INF/libraries/";

#[derive(Clone, Debug)]
pub enum Kind {
    /// authlib jar (or a pre-1.18 server/client jar with authlib classes inside).
    Authlib { version: Option<String> },
    /// 1.18+ server bundler jar with authlib embedded under META-INF/libraries.
    Server { entry: String, authlib_version: String, mc_version: Option<String> },
}

impl Kind {
    pub fn describe(&self) -> String {
        match self {
            Kind::Authlib { version: Some(v) } => format!("authlib {v}"),
            Kind::Authlib { version: None } => "authlib".into(),
            Kind::Server { authlib_version, mc_version, .. } => match mc_version {
                Some(mc) => crate::tr!(
                    format!("Minecraft server {mc} (authlib {authlib_version})"),
                    format!("сервер Minecraft {mc} (authlib {authlib_version})")
                ),
                None => crate::tr!(
                    format!("Minecraft server (authlib {authlib_version})"),
                    format!("сервер Minecraft (authlib {authlib_version})")
                ),
            },
        }
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub classes: Vec<(String, Vec<Change>)>,
    pub removed_signatures: usize,
    pub already_hooked: bool,
}

pub struct Hashes {
    pub size: u64,
    pub sha1: String,
    pub sha256: String,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hashes(data: &[u8]) -> Hashes {
    Hashes {
        size: data.len() as u64,
        sha1: hex(&sha1::Sha1::digest(data)),
        sha256: hex(&sha2::Sha256::digest(data)),
    }
}

pub fn open(path: &Path) -> Result<ZipArchive<File>> {
    let f = File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => UserError::NotFound(path.to_path_buf()).into(),
        _ => anyhow::Error::new(e).context(path.display().to_string()),
    })?;
    ZipArchive::new(f).map_err(|_| UserError::NotAJar(path.to_path_buf()).into())
}

fn read_entry<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str) -> Result<Option<Vec<u8>>> {
    match zip.by_name(name) {
        Ok(mut f) => {
            let mut buf = Vec::new();
            f.read_to_end(&mut buf)?;
            Ok(Some(buf))
        }
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn version_from_name(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let v = stem.strip_prefix("authlib-")?;
    let end = v.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(v.len());
    let v = v[..end].trim_end_matches('.');
    (!v.is_empty()).then(|| v.to_string())
}

/// (line index, library path, version) of the authlib entry in a bundler's libraries.list.
fn bundled_authlib(list: &str) -> Option<(usize, String, String)> {
    list.lines().enumerate().find_map(|(i, l)| {
        let f: Vec<&str> = l.split('\t').collect();
        let v = f.get(1)?.strip_prefix("com.mojang:authlib:")?;
        (f.len() == 3).then(|| (i, f[2].to_string(), v.to_string()))
    })
}

fn has_session_class<R: Read + Seek>(zip: &ZipArchive<R>) -> bool {
    SESSION_CLASSES.iter().any(|c| zip.index_for_name(&format!("{c}.class")).is_some())
}

/// What kind of jar this is; `Ok(None)` = unrelated jar.
pub fn detect(path: &Path) -> Result<Option<Kind>> {
    let mut zip = open(path)?;
    detect_zip(&mut zip, path)
}

fn detect_zip<R: Read + Seek>(zip: &mut ZipArchive<R>, path: &Path) -> Result<Option<Kind>> {
    if let Some(list) = read_entry(zip, BUNDLER_LIST)? {
        let list = String::from_utf8_lossy(&list);
        let Some((_, p, v)) = bundled_authlib(&list) else {
            return Err(UserError::NoAuthlibInServer.into());
        };
        let mc_version = read_entry(zip, BUNDLER_VERSIONS)?
            .and_then(|b| String::from_utf8_lossy(&b).lines().next().and_then(|l| l.split('\t').nth(1).map(str::to_string)));
        return Ok(Some(Kind::Server { entry: format!("{BUNDLER_DIR}{p}"), authlib_version: v, mc_version }));
    }
    Ok(has_session_class(zip).then(|| Kind::Authlib { version: version_from_name(path) }))
}

fn patch_authlib<R: Read + Seek, W: Write + Seek>(
    zip: &mut ZipArchive<R>,
    out: &mut ZipWriter<W>,
    opts: &Options,
) -> Result<Report> {
    let mut ctx = JarInfo::default();
    if let Some(d) = read_entry(zip, &format!("{USER_API_INTERFACE}.class"))? {
        ctx.has_offline_properties = ClassFile::parse(&d)?
            .has_field("OFFLINE_PROPERTIES", "Lcom/mojang/authlib/minecraft/UserApiService$UserProperties;");
    }
    let deflate = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut report = Report::default();
    let mut session_seen = false;
    let mut routes_hooked = false;

    for i in 0..zip.len() {
        let name = zip.by_index_raw(i)?.name()?.into_owned();
        if name == HOOK_ENTRY {
            continue;
        }
        if is_signature_file(&name) {
            report.removed_signatures += 1;
            continue;
        }
        if name.starts_with("com/mojang/") && name.ends_with(".class") {
            let data = read_entry(zip, &name)?.unwrap_or_default();
            let mut cf = ClassFile::parse(&data).with_context(|| format!("parsing {name}"))?;
            let cls = cf.this_name();
            if SESSION_CLASSES.contains(&cls.as_str()) {
                session_seen = true;
                // Already patched by us: call sites target the hook, only its routes change.
                if cf.cp.iter().any(|e| matches!(e, Cp::Utf8(b) if b == patch::HOOK.as_bytes())) {
                    routes_hooked = true;
                    report.already_hooked = true;
                }
            }
            let changes = patch::patch_class(&mut cf, opts, &ctx).with_context(|| format!("patching {name}"))?;
            if !changes.is_empty() {
                routes_hooked |= changes.iter().any(Change::hooks_routes);
                report.classes.push((cls, changes));
                out.start_file(name.as_str(), deflate)?;
                out.write_all(&cf.to_bytes())?;
                continue;
            }
        }
        out.raw_copy_file(zip.by_index_raw(i)?)?;
    }
    if !session_seen {
        return Err(UserError::NotAuthlib(PathBuf::new()).into());
    }
    if !routes_hooked {
        return Err(UserError::UnknownLayout.into());
    }
    out.start_file(HOOK_ENTRY, deflate)?;
    out.write_all(&patch::build_hook(opts)?)?;
    Ok(report)
}

/// Patches the embedded authlib and updates its SHA-256 in META-INF/libraries.list, so the
/// bundler extracts the patched copy instead of restoring the original into libraries/.
fn patch_bundler<W: Write + Seek>(
    zip: &mut ZipArchive<File>,
    out: &mut ZipWriter<W>,
    opts: &Options,
    entry: &str,
) -> Result<Report> {
    let list = String::from_utf8_lossy(&read_entry(zip, BUNDLER_LIST)?.unwrap_or_default()).into_owned();
    let (line, _, _) = bundled_authlib(&list).ok_or(UserError::NoAuthlibInServer)?;
    let inner = read_entry(zip, entry)?.ok_or(UserError::NoAuthlibInServer)?;
    let mut inner_zip = ZipArchive::new(Cursor::new(inner)).context("embedded authlib")?;
    let mut inner_out = ZipWriter::new(Cursor::new(Vec::new()));
    let report = patch_authlib(&mut inner_zip, &mut inner_out, opts)?;
    let patched = inner_out.finish()?.into_inner();
    let sha = hashes(&patched).sha256;

    let mut new_list = list
        .lines()
        .enumerate()
        .map(|(i, l)| {
            if i != line {
                return l.to_string();
            }
            let mut f: Vec<&str> = l.split('\t').collect();
            f[0] = &sha;
            f.join("\t")
        })
        .collect::<Vec<_>>()
        .join("\n");
    if list.ends_with('\n') {
        new_list.push('\n');
    }

    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflate = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for i in 0..zip.len() {
        let name = zip.by_index_raw(i)?.name()?.into_owned();
        if name == entry {
            out.start_file(name.as_str(), stored)?;
            out.write_all(&patched)?;
        } else if name == BUNDLER_LIST {
            out.start_file(name.as_str(), deflate)?;
            out.write_all(new_list.as_bytes())?;
        } else {
            out.raw_copy_file(zip.by_index_raw(i)?)?;
        }
    }
    Ok(report)
}

fn is_signature_file(name: &str) -> bool {
    let u = name.to_ascii_uppercase();
    u.starts_with("META-INF/") && !u[9..].contains('/') && [".SF", ".RSA", ".DSA", ".EC"].iter().any(|e| u.ends_with(e))
}

/// What happened to the backup of an in-place patched file.
#[derive(Clone, Debug)]
pub enum Backup {
    Created(PathBuf),
    /// An older backup exists and was kept (it holds the original file).
    Kept(PathBuf),
}

/// Patches `input` into `output` (may be the same file; written atomically via a temp file).
/// `backup`: copy the input there first (only once the patch has succeeded in memory).
pub fn patch_file(
    input: &Path,
    output: &Path,
    kind: &Kind,
    opts: &Options,
    backup: Option<&Path>,
) -> Result<(Report, Hashes, Option<Backup>)> {
    let mut zip = open(input)?;
    let mut buf = ZipWriter::new(Cursor::new(Vec::new()));
    let report = match kind {
        Kind::Server { entry, .. } => patch_bundler(&mut zip, &mut buf, opts, entry)?,
        Kind::Authlib { .. } => patch_authlib(&mut zip, &mut buf, opts).map_err(|e| match e.downcast_ref::<UserError>() {
            Some(UserError::NotAuthlib(_)) => UserError::NotAuthlib(input.to_path_buf()).into(),
            _ => e,
        })?,
    };
    drop(zip);
    let data = buf.finish()?.into_inner();

    let backup = match backup {
        Some(b) if b.exists() => Some(Backup::Kept(b.to_path_buf())),
        Some(b) => {
            std::fs::copy(input, b).with_context(|| b.display().to_string())?;
            Some(Backup::Created(b.to_path_buf()))
        }
        None => None,
    };

    if let Some(d) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).with_context(|| d.display().to_string())?;
    }
    let mut tmp_name = output.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".tmp");
    let tmp = output.with_file_name(tmp_name);
    std::fs::write(&tmp, &data).with_context(|| tmp.display().to_string())?;
    if let Err(e) = std::fs::rename(&tmp, output) {
        let _ = std::fs::remove_file(&tmp);
        return Err(anyhow::Error::new(e).context(output.display().to_string()));
    }
    Ok((report, hashes(&data), backup))
}

pub struct InfoData {
    pub kind: Option<Kind>,
    pub session_class: Option<String>,
    pub strings: Vec<String>,
    pub routes: Option<Routes>,
    pub user_agent: Option<String>,
}

pub fn info(path: &Path) -> Result<InfoData> {
    let mut outer = open(path)?;
    let kind = detect_zip(&mut outer, path)?;
    match &kind {
        Some(Kind::Server { entry, .. }) => {
            let inner = read_entry(&mut outer, entry)?.ok_or(UserError::NoAuthlibInServer)?;
            info_zip(kind, ZipArchive::new(Cursor::new(inner))?)
        }
        _ => info_zip(kind, outer),
    }
}

fn info_zip<R: Read + Seek>(kind: Option<Kind>, mut zip: ZipArchive<R>) -> Result<InfoData> {
    let mut data = InfoData { kind, session_class: None, strings: Vec::new(), routes: None, user_agent: None };
    for cls in SESSION_CLASSES {
        if let Some(bytes) = read_entry(&mut zip, &format!("{cls}.class"))? {
            data.strings = patch::session_urls(&ClassFile::parse(&bytes)?);
            data.session_class = Some(cls.to_string());
        }
    }
    if let Some(h) = read_entry(&mut zip, HOOK_ENTRY)? {
        data.routes = Some(patch::read_hook_routes(&h)?);
        data.user_agent = patch::read_hook_user_agent(&h);
    }
    Ok(data)
}
