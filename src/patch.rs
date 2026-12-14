//! Patches applied to authlib classes.

use crate::classfile::{ClassFile, Cp, instructions};
use anyhow::{Context, Result, bail};

pub const HOOK: &str = "com/mojang/authlib/patch/AuthPatchHooks";
pub const HOOK_ENTRY: &str = "com/mojang/authlib/patch/AuthPatchHooks.class";
const HOOK_CLASS: &[u8] = include_bytes!("../assets/AuthPatchHooks.class");

const PH_JOIN: &str = "@@AUTHPATCH_JOIN@@";
const PH_HAS_JOINED: &str = "@@AUTHPATCH_HAS_JOINED@@";
const PH_PROFILE: &str = "@@AUTHPATCH_PROFILE@@";
const PH_USER_AGENT: &str = "@@AUTHPATCH_USER_AGENT@@";
const PH_LOG: &str = "@@AUTHPATCH_LOG@@";

/// What TaoGunner's SkinFix sends; enough to get past Cloudflare's bot check.
pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0";

/// Session service implementations across authlib generations
/// (1.x-9.x yggdrasil package, 10+ services package).
pub const SESSION_CLASSES: &[&str] = &[
    "com/mojang/authlib/yggdrasil/YggdrasilMinecraftSessionService",
    "com/mojang/authlib/services/MinecraftServicesSessionService",
];

const USER_API_CLASSES: &[&str] = &[
    "com/mojang/authlib/yggdrasil/YggdrasilUserApiService",
    "com/mojang/authlib/services/MinecraftServicesUserApiService",
];

pub const USER_API_INTERFACE: &str = "com/mojang/authlib/minecraft/UserApiService";
const USER_PROPS_DESC: &str = "Lcom/mojang/authlib/minecraft/UserApiService$UserProperties;";
const PROPERTY_DESC: &str = "Lcom/mojang/authlib/properties/Property;";
const SIGNATURE_STATE: &str = "com/mojang/authlib/SignatureState";

#[derive(Clone, Debug)]
pub struct Routes {
    pub join: String,
    pub has_joined: String,
    /// `{uuid}` is replaced with the undashed UUID; otherwise the UUID is appended.
    pub profile: String,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub routes: Routes,
    pub textures: bool,
    pub signatures: bool,
    pub user_api: bool,
    /// Sent with every authlib request; empty = Java's default.
    pub user_agent: String,
    /// Print a line to stdout when the patched authlib is loaded.
    pub log: bool,
}

#[derive(Default, Debug)]
pub struct JarInfo {
    /// Whether `UserApiService.OFFLINE_PROPERTIES` exists in this authlib.
    pub has_offline_properties: bool,
}

/// One change applied to a class (localized for display in `ui`).
#[derive(Clone, Debug)]
pub enum Change {
    ConstantUrl(usize),
    DiscoveryUrl(usize),
    LiteralUrl { from: String, to: String },
    HasSignature(usize),
    SignatureValidation(usize),
    SignatureStateSigned,
    TextureWhitelist(&'static str),
    OfflineUserApi,
    UserAgent(usize),
}

impl Change {
    /// Whether this change redirects session URLs.
    pub fn hooks_routes(&self) -> bool {
        matches!(self, Change::ConstantUrl(_) | Change::DiscoveryUrl(_) | Change::LiteralUrl { .. })
    }
}

/// Builds the hook class with the configured routes baked into its constant pool.
pub fn build_hook(opts: &Options) -> Result<Vec<u8>> {
    let mut cf = ClassFile::parse(HOOK_CLASS)?;
    let r = &opts.routes;
    let log = if opts.log { "1".to_string() } else { String::new() };
    for (ph, val) in [
        (PH_JOIN, &r.join),
        (PH_HAS_JOINED, &r.has_joined),
        (PH_PROFILE, &r.profile),
        (PH_USER_AGENT, &opts.user_agent),
        (PH_LOG, &log),
    ] {
        if cf.replace_utf8(ph, val) != 1 {
            bail!("hook placeholder {ph} not found");
        }
    }
    Ok(cf.to_bytes())
}

/// Reads routes from an already injected hook class (ConstantValue of its static fields).
pub fn read_hook_routes(data: &[u8]) -> Result<Routes> {
    let cf = ClassFile::parse(data)?;
    Ok(Routes {
        join: hook_constant(&cf, "JOIN")?,
        has_joined: hook_constant(&cf, "HAS_JOINED")?,
        profile: hook_constant(&cf, "PROFILE")?,
    })
}

/// The User-Agent baked into a hook; `None` for hooks without one (older patcher builds or disabled).
pub fn read_hook_user_agent(data: &[u8]) -> Option<String> {
    let cf = ClassFile::parse(data).ok()?;
    hook_constant(&cf, "USER_AGENT").ok().filter(|ua| !ua.is_empty())
}

fn hook_constant(cf: &ClassFile, name: &str) -> Result<String> {
    let f = cf.fields.iter().find(|f| cf.utf8(f.name) == name).context("hook field missing")?;
    let a = f.attrs.iter().find(|a| cf.utf8(a.name) == "ConstantValue").context("no ConstantValue")?;
    let idx = u16::from_be_bytes([a.data[0], a.data[1]]);
    match cf.cp.get(idx as usize) {
        Some(Cp::String(u)) => Ok(cf.utf8(*u)),
        _ => bail!("bad ConstantValue"),
    }
}

/// Applies all enabled patches to one class. Returns a log of what changed (empty = untouched).
pub fn patch_class(cf: &mut ClassFile, opts: &Options, ctx: &JarInfo) -> Result<Vec<Change>> {
    let name = cf.this_name();
    let mut log = Vec::new();

    // Only authlib's own HTTP calls; pre-1.18 fat server jars also contain Minecraft classes.
    if !opts.user_agent.is_empty() && name.starts_with("com/mojang/authlib/") && name != HOOK {
        retarget_open_connection(cf, &mut log)?;
    }

    if SESSION_CLASSES.contains(&name.as_str()) {
        retarget_session_calls(cf, opts, &mut log)?;
        replace_custom_url_literals(cf, &opts.routes, &mut log)?;
        if opts.signatures {
            let desc = format!("({PROPERTY_DESC})L{SIGNATURE_STATE};");
            if let Some(m) = cf.method_index("getPropertySignatureState", &desc) {
                let f = cf.add_fieldref(SIGNATURE_STATE, "SIGNED", &format!("L{SIGNATURE_STATE};"))?;
                let [hi, lo] = f.to_be_bytes();
                cf.replace_body(m, 1, vec![0xB2, hi, lo, 0xB0])?; // getstatic SIGNED; areturn
                log.push(Change::SignatureStateSigned);
            }
        }
    }

    if opts.textures {
        for mname in ["isWhitelistedDomain", "isAllowedTextureDomain"] {
            if let Some(m) = cf.method_index(mname, "(Ljava/lang/String;)Z") {
                if cf.code(m)?.is_some() {
                    cf.replace_body(m, 1, vec![0x04, 0xAC])?; // iconst_1; ireturn
                    log.push(Change::TextureWhitelist(mname));
                }
            }
        }
    }

    if opts.user_api && ctx.has_offline_properties && USER_API_CLASSES.contains(&name.as_str()) {
        if let Some(m) = cf.method_index("fetchProperties", &format!("(){USER_PROPS_DESC}")) {
            let f = cf.add_fieldref(USER_API_INTERFACE, "OFFLINE_PROPERTIES", USER_PROPS_DESC)?;
            let [hi, lo] = f.to_be_bytes();
            cf.replace_body(m, 1, vec![0xB2, hi, lo, 0xB0])?;
            log.push(Change::OfflineUserApi);
        }
    }

    Ok(log)
}

/// Rewrites call sites in place to static hook methods with an identical stack effect,
/// so code length, branch offsets and stack map frames stay valid.
fn retarget_session_calls(cf: &mut ClassFile, opts: &Options, log: &mut Vec<Change>) -> Result<()> {
    let mut counts = [0usize; 4];
    for m in 0..cf.methods.len() {
        let Some(mut code) = cf.code(m)? else { continue };
        let mut changed = false;
        // authlib 4.x/5.x: `keys.stream().noneMatch(k -> k.validateProperty(p))` throws when
        // Mojang's public keys could not be fetched (empty set), whatever validateProperty returns.
        let uses_keyset = opts.signatures
            && instructions(&code.code)?.into_iter().any(|(pc, op, _)| {
                matches!(op, 0xB6 | 0xB9)
                    && cf
                        .member_ref(u16::from_be_bytes([code.code[pc + 1], code.code[pc + 2]]))
                        .is_some_and(|(o, n, _)| n == "keys" && o.ends_with("/ServicesKeySet"))
            });
        for (pc, op, _) in instructions(&code.code)? {
            if !matches!(op, 0xB6 | 0xB8 | 0xB9) {
                continue;
            }
            let idx = u16::from_be_bytes([code.code[pc + 1], code.code[pc + 2]]);
            let Some((owner, name, desc)) = cf.member_ref(idx) else { continue };
            if owner == HOOK {
                continue;
            }
            let target = match (op, name.as_str(), desc.as_str()) {
                (0xB8, "constantURL", "(Ljava/lang/String;)Ljava/net/URL;") => {
                    counts[0] += 1;
                    Some(("constantURL", "(Ljava/lang/String;)Ljava/net/URL;"))
                }
                (0xB6, "getUrl", d) if d.ends_with(";Ljava/lang/String;)Ljava/lang/String;") && owner.contains("Discovery") => {
                    counts[1] += 1;
                    Some(("getUrl", "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/String;)Ljava/lang/String;"))
                }
                (0xB6, "hasSignature", "()Z") if opts.signatures && owner.ends_with("/Property") => {
                    counts[2] += 1;
                    Some(("alwaysTrue", "(Ljava/lang/Object;)Z"))
                }
                (0xB6, "isSignatureValid", "(Ljava/security/PublicKey;)Z") | (0xB6 | 0xB9, "validateProperty", _)
                    if opts.signatures && (name != "validateProperty" || desc == format!("({PROPERTY_DESC})Z")) =>
                {
                    counts[3] += 1;
                    Some(("alwaysTrue", "(Ljava/lang/Object;Ljava/lang/Object;)Z"))
                }
                (0xB9, "noneMatch", "(Ljava/util/function/Predicate;)Z") if uses_keyset && owner == "java/util/stream/Stream" => {
                    counts[3] += 1;
                    Some(("alwaysFalse", "(Ljava/lang/Object;Ljava/lang/Object;)Z"))
                }
                _ => None,
            };
            if let Some((hname, hdesc)) = target {
                let r = cf.add_methodref(HOOK, hname, hdesc)?;
                let [hi, lo] = r.to_be_bytes();
                code.code[pc] = 0xB8;
                code.code[pc + 1] = hi;
                code.code[pc + 2] = lo;
                if op == 0xB9 {
                    code.code[pc + 3] = 0x00; // nop
                    code.code[pc + 4] = 0x00; // nop
                }
                changed = true;
            }
        }
        if changed {
            cf.set_code(m, &code)?;
        }
    }
    let [url, discovery, has_sig, validate] = counts;
    if url > 0 {
        log.push(Change::ConstantUrl(url));
    }
    if discovery > 0 {
        log.push(Change::DiscoveryUrl(discovery));
    }
    if has_sig > 0 {
        log.push(Change::HasSignature(has_sig));
    }
    if validate > 0 {
        log.push(Change::SignatureValidation(validate));
    }
    Ok(())
}

/// `URL.openConnection(Proxy)` -> `AuthPatchHooks.openConnection(URL, Proxy)`, which sets the
/// User-Agent. Same stack effect and length (invokevirtual and invokestatic are both 3 bytes).
fn retarget_open_connection(cf: &mut ClassFile, log: &mut Vec<Change>) -> Result<()> {
    const DESC: &str = "(Ljava/net/Proxy;)Ljava/net/URLConnection;";
    let mut count = 0;
    for m in 0..cf.methods.len() {
        let Some(mut code) = cf.code(m)? else { continue };
        let mut changed = false;
        for (pc, op, _) in instructions(&code.code)? {
            if op != 0xB6 {
                continue;
            }
            let idx = u16::from_be_bytes([code.code[pc + 1], code.code[pc + 2]]);
            if !cf.member_ref(idx).is_some_and(|(o, n, d)| o == "java/net/URL" && n == "openConnection" && d == DESC) {
                continue;
            }
            let r = cf.add_methodref(HOOK, "openConnection", "(Ljava/net/URL;Ljava/net/Proxy;)Ljava/net/URLConnection;")?;
            let [hi, lo] = r.to_be_bytes();
            code.code[pc..pc + 3].copy_from_slice(&[0xB8, hi, lo]);
            changed = true;
            count += 1;
        }
        if changed {
            cf.set_code(m, &code)?;
        }
    }
    if count > 0 {
        log.push(Change::UserAgent(count));
    }
    Ok(())
}

/// Already patched jars (e.g. TaoGunner's SkinFix) contain hard-coded URLs instead of
/// Mojang's `/session/minecraft/...` paths; replace those literals directly.
fn replace_custom_url_literals(cf: &mut ClassFile, routes: &Routes, log: &mut Vec<Change>) -> Result<()> {
    for (idx, value) in cf.string_constants() {
        let v = value.trim();
        let lower = v.to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) || v.contains("/session/minecraft/") {
            continue;
        }
        let new = if lower.contains("hasjoined") {
            routes.has_joined.clone()
        } else if lower.contains("join") {
            routes.join.clone()
        } else if lower.contains("profile") {
            // Literal is a prefix; the code appends the UUID itself.
            match routes.profile.strip_suffix("{uuid}") {
                Some(p) if !p.contains("{uuid}") => p.to_string(),
                None if !routes.profile.contains("{uuid}") => routes.profile.clone(),
                _ => return Err(crate::errors::UserError::ProfileUuidNotAtEnd.into()),
            }
        } else {
            continue;
        };
        if new != value {
            cf.set_string_constant(idx, &new)?;
            log.push(Change::LiteralUrl { from: value.clone(), to: new });
        }
    }
    Ok(())
}

/// Lists URL-like strings of a session class for `info`.
pub fn session_urls(cf: &ClassFile) -> Vec<String> {
    cf.string_constants()
        .into_iter()
        .map(|(_, s)| s)
        .filter(|s| s.contains("http") || s.contains("/session/minecraft") || s.contains('\u{1}'))
        .map(|s| s.replace('\u{1}', "<arg>"))
        .collect()
}
