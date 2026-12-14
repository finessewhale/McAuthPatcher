# authlib-patcher

Patches Mojang authlib (1.5.x – 13.x+) in bytecode, without recompiling:

- session routes join / hasJoined / profile -> your own server (an injected `com.mojang.authlib.patch.AuthPatchHooks` class);
- texture domain whitelist disabled (skins from any host);
- property signatures always treated as valid (`SIGNED`);
- `fetchProperties` -> offline privileges (chat/servers/realms) where available;
- META-INF signatures removed.

Works on original jars, on TaoGunner's skinfix jars, and on jars already patched by this tool (it simply rewrites the routes).

## Download

Ready-made binaries are on the [Releases](https://github.com/finessewhale/McAuthPatcher/releases) page:

| Platform | Archive |
|----------|---------|
| Windows x64 / ARM64 | `authlib-patcher-<version>-windows-x64.zip` / `-windows-arm64.zip` |
| Linux x64 / ARM64 (static, any distro) | `authlib-patcher-<version>-linux-x64.tar.gz` / `-linux-arm64.tar.gz` |
| macOS Intel / Apple Silicon | `authlib-patcher-<version>-macos-x64.tar.gz` / `-macos-arm64.tar.gz` |

`SHA256SUMS.txt` lists the checksums. The binaries aren't signed:
- **Windows:** SmartScreen may warn; click "More info" -> "Run anyway".
- **macOS:** remove the quarantine flag with `xattr -d com.apple.quarantine authlib-patcher`.

### Publishing a release (maintainers)
`.github/workflows/release.yml` builds all six targets and creates the release when a `v*` tag is pushed:

    git tag v0.2.0 && git push origin v0.2.0

- Bump `version` in `Cargo.toml` first, because `--version` shows it.
- Tags with a dash, like `v0.2.0-rc1`, are published as pre-releases.
- Running the workflow manually (Actions -> Release -> Run workflow) only builds the archives, which you can download from the run page.

## Build

You need the latest stable Rust toolchain. The project uses edition 2024, which requires at least Rust 1.85, and dependencies may need a newer version. All dependencies are pure Rust, so besides Rust you only need the platform linker. A JDK (8 or newer) is needed only to rebuild the hook class (see the end of this file); the compiled class is already in `assets/`.

### Windows
1. Install the C++ build tools, which provide the MSVC linker that Rust uses:
   - [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the **Desktop development with C++** workload (MSVC + Windows SDK), or
   - `winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"`
2. Install Rust with [rustup-init.exe](https://rustup.rs) or `winget install Rustlang.Rustup`, keeping the default `x86_64-pc-windows-msvc` toolchain (`aarch64-pc-windows-msvc` on ARM).
3. Open a new terminal and check: `rustc --version` and `cargo --version`.
4. Optional: `winget install Microsoft.OpenJDK.21` for the hook rebuild.

### macOS
1. Install the Command Line Tools (clang and the linker): `xcode-select --install`
2. Install Rust: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`, or `brew install rustup && rustup-init`.
3. `source "$HOME/.cargo/env"` (or open a new terminal), then run `rustc --version`.
4. Optional: `brew install openjdk@21` for the hook rebuild.

### Linux
1. Install a C toolchain (linker) and curl:
   - Debian/Ubuntu: `sudo apt update && sudo apt install -y build-essential curl`
   - Fedora/RHEL: `sudo dnf install -y gcc curl`
   - Arch: `sudo pacman -S --needed base-devel curl`
   - Alpine: `apk add build-base curl`
2. Install Rust: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`
3. `source "$HOME/.cargo/env"`, then run `rustc --version`.
4. Optional: `openjdk-21-jdk-headless` (apt), `java-21-openjdk-devel` (dnf) or `jdk21-openjdk` (pacman) for the hook rebuild.

### Compile

    cargo build --release

The binary is `target/release/authlib-patcher` (`.exe` on Windows); it is self-contained, so copy it anywhere. To install it into `~/.cargo/bin`, which is on PATH, run `cargo install --path .`. Update an existing toolchain with `rustup update stable`.

## Usage

### Wizard (easiest)
Double-click `authlib-patcher.exe` or drag jars/folders onto it. The wizard asks for the files, the server URL and routes (with validation), which extra patches to apply, and where to save the result (a `*-patched.jar` copy, or replace the original and keep a `.bak`). The settings can be saved to `authlib-patcher.toml` next to the exe.

### Command line
    authlib-patcher patch authlib-13.0.85.jar -o out.jar ^
        --base http://127.0.0.1:8080 ^
        --join /join --has-joined /hasJoined --profile "/gameprofile?uuid={uuid}"

    authlib-patcher patch .minecraft\libraries\com\mojang\authlib -o patched\   # batch: folders are searched recursively
    authlib-patcher patch server.jar -i                                        # in place, server.jar.bak is kept
    authlib-patcher info out.jar server.jar

- With no `-o`, the result is written next to the input as `<name>-patched.jar`. `-i` overwrites the input, and an existing `.bak` is never overwritten (`--no-backup` turns the backup off).
- The summary shows size, SHA-1 and SHA-256 for each output, which you need for the launcher's version JSON.
- `-q` prints only the summary. The exit code is non-zero if anything failed.
- Errors come with a "what to do" hint, for example when a file is locked by a running Minecraft or launcher.

### Config
    authlib-patcher config --init                                   # create authlib-patcher.toml
    authlib-patcher config -b http://host:8080 --join /join ...     # change values
    authlib-patcher config                                          # show

The config is looked up in this order: `-c <file>`, `./authlib-patcher.toml`, then next to the exe. Command-line flags override it. `patch --save-config` stores the effective settings.

### Language
Russian or English is picked from the system locale. Override it with `--lang ru|en` or the `AUTHLIB_PATCHER_LANG` environment variable.

### Server (1.18+, vanilla bundler / Paper)
The server bundler checks the SHA-256 of libraries/ against META-INF/libraries.list and restores the original authlib. So patch server.jar itself:

    authlib-patcher patch server.jar -i --base http://127.0.0.1:8080 ...

The embedded authlib is patched and its hash in libraries.list is updated; on startup the server extracts the patched copy itself.

## Routes
Each route is either relative to `--base` (it starts with `/`) or an absolute `http(s)://` URL; with only absolute URLs, `--base` isn't needed. If a route is omitted, the Mojang path is used: `/session/minecraft/join`, `/session/minecraft/hasJoined`, `/session/minecraft/profile/{uuid}`.

What your server receives:

| Route | Who calls it | Request | Expected response |
|-------|--------------|---------|-------------------|
| join | game client, before connecting to a server | `POST <join>` with JSON `{"accessToken", "selectedProfile", "serverId"}` | `204` |
| hasJoined | game server, when the player connects | `GET <hasJoined>?username=&serverId=[&ip=]` | `200` with the game profile JSON, or `204` if the player did not join |
| profile | client and server: skins, player heads, profile refresh | `GET <profile>`, plus `unsigned=false` on newer authlib | `200` with the game profile JSON |

### Profile route and `{uuid}`
- `{uuid}` is replaced with the player's UUID **without dashes**, e.g. `069a79f444e94726a5befca90e38aaf5`.
- `{uuid}` is optional: without it the UUID is appended to the end. These two are the same:
  `--profile "/gameprofile?uuid={uuid}"` and `--profile "/gameprofile?uuid="`.
- Path and query styles both work: `/profile/{uuid}`, `/gameprofile?uuid={uuid}`, `/api/players/{uuid}/profile`.
- authlib adds `unsigned=false` on its own, joining with `&` if the URL already has a query and `?` otherwise. The request becomes `/gameprofile?uuid=<uuid>&unsigned=false`, so the server must ignore unknown query parameters.
- For TaoGunner's skinfix jars, `{uuid}` must be at the very end. Those jars have the URL hard-coded and append the UUID themselves, so `/profile/{uuid}/x` is rejected with an error.
- Wrap the value in quotes: `?`, `&`, `{` and `}` are special in shells.

### Game profile JSON
hasJoined and profile return the standard Yggdrasil format. With the signature patch enabled, `signature` may be empty or omitted:

```json
{
  "id": "069a79f444e94726a5befca90e38aaf5",
  "name": "Steve",
  "properties": [
    { "name": "textures", "value": "<base64 of the textures JSON>" }
  ]
}
```

The textures JSON:

```json
{
  "timestamp": 1735689600000,
  "profileId": "069a79f444e94726a5befca90e38aaf5",
  "profileName": "Steve",
  "textures": {
    "SKIN": { "url": "https://cdn.example.com/skin.png", "metadata": { "model": "slim" } },
    "CAPE": { "url": "https://cdn.example.com/cape.png" }
  }
}
```

Omit `metadata` for classic (Steve) skins. With the texture patch enabled, skins and capes may come from any domain.

## Patches
| Patch | Effect | Turn off with |
|-------|--------|---------------|
| routes | join / hasJoined / profile go to your server | (always on) |
| textures | skins and capes are allowed from any domain | `--no-textures` |
| signatures | unsigned or invalidly signed profile properties are accepted. On authlib 4.x/5.x this also works when Mojang's public keys can't be downloaded (offline or blocked hosts). | `--no-signatures` |
| user-api | chat, multiplayer and Realms are allowed without a request to Mojang (authlib versions that have offline properties) | `--no-user-api` |
| user-agent | every authlib HTTP request sends `User-Agent: Mozilla/5.0` instead of `Java/<version>`, which Cloudflare and similar WAFs often block. Change it with `--user-agent "MyLauncher/1.0"` or `user-agent = "..."` in the config. | `--no-user-agent` |
| log message | when the session service is created, the game/server log gets `[authlib-patcher] patched authlib loaded: join=..., hasJoined=..., profile=...`, so you can see that the patched jar is used and where it points | `--no-log` |

## HTTPS
`https://` works for every authlib version (tested 1.5.21–13.0.85 and the skinfix jars). It uses the JVM's own `HttpURLConnection`, and the hook doesn't care about the scheme. The certificate has to be trusted by the Java that runs the game or server:
- Public CAs (Let's Encrypt and others) work out of the box on any modern Java. Java 8 older than `8u141` doesn't know the Let's Encrypt root, so update the bundled JRE.
- Self-signed certificates must be imported into that Java's `lib/security/cacerts` (`keytool -importcert ...`); otherwise you get `PKIX path building failed`.
- The server must speak TLS 1.2, since Java 8 has no TLS 1.3 before 8u261.
- Java does not follow redirects from `http://` to `https://`. If your jars were patched with `http://`, either re-patch them with `https://` (recommended, because `/join` carries the player's access token) or keep the auth routes answering on plain HTTP.


## Dev
### Hook rebuild (only if AuthPatchHooks.java is changed)
```sh
    javac --release 8 -d tmp hook\com\mojang\authlib\patch\AuthPatchHooks.java
    copy tmp\com\mojang\authlib\patch\AuthPatchHooks.class assets\
```

## Special thanks
**TaoGunner** for the original authlib SkinFix patch, which made it possible to understand which places in authlib need patching and served as the reference for this tool. His thread on RuBukkit: [[1.7.10 - 26.1.2] Authlib SkinFix - авторизация и работающие скины своими руками](https://rubukkit.org/threads/1-7-10-26-1-2-authlib-skinfix-avtorizacia-i-rabotausie-skiny-svoimi-rukami.120082/)
