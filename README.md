# authlib-patcher

Patches Mojang authlib (1.5.x – 13.x+) in bytecode, without recompiling:

- session routes join / hasJoined / profile -> your own server (an injected `com.mojang.authlib.patch.AuthPatchHooks` class);
- texture domain whitelist disabled (skins from any host);
- property signatures always treated as valid (`SIGNED`);
- `fetchProperties` -> offline privileges (chat/servers/realms) where available;
- META-INF signatures removed.

Works on original jars, on TaoGunner's skinfix jars, and on jars already patched by this tool (it simply rewrites the routes).

## Build
    cargo build --release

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
