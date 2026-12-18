# Kingartstudio [Beginner Friendly]

<img src="assets/icons/kingartstudio.svg" alt="Orange T. rex biting the Roblox symbol" width="128">

Kingartstudio (Kindergarten Studio) is a compact Android editor for Roblox projects. The main bar puts **Project**, **Edit**, **Play / Stop**, **Publish**, **Roblox Account**, and **AI** together. **All tools** opens the full editor.

## Connect ChatGPT Web

1. Set up the [Kingartstudio HTTPS relay](mcp-relay/kingartstudio/README.md). Enter its HTTPS origin once in **AI**, or install an APK that already has the address included.
2. Tap **Connect and open ChatGPT**. On first use, copy the setup link and add it in an [eligible ChatGPT workspace](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt) under **Plugins → + → Add custom MCP server**. Choose **No authentication**, since the private URL already contains the credential. Select the resulting plugin in your chat.
3. Return to Kingartstudio for Roblox sign-in, publish dialogs, and tool approvals that need a tap. The Android foreground service keeps the editor and playtest accessible to MCP while you switch apps. The notification returns you to the editor. **Disconnect** ends the session and turns off reconnect-on-launch.

Kingartstudio reuses the same private link when it restores an opted-in session. Android can stop services after app termination, a force stop, or system restrictions. Keep the project open and the service active during remote work.

### Optional MCP QuickConnect

In an APK with Cloudflared bundled, tap **AI → Auto Setup HTTPS**. The app starts its authenticated local MCP server, opens a Cloudflare Quick Tunnel, and shows the HTTPS endpoint once MCP responds. **Copy Endpoint** provides a private URL for web connectors. **Copy MCP Configuration** copies Streamable HTTP configuration with a bearer header. Keep both private. No Cloudflare token or AI API key is required.

**Stop Tunnel** closes the public connection. **Reconnect** starts a new tunnel with a new URL, which must be updated in the external client. Android's foreground service keeps the connection available while the app process is alive. Quick Tunnels are temporary and do not support SSE. The MCP server uses JSON responses over Streamable HTTP. The existing self-hosted relay remains available for a fixed URL.

QuickConnect tries HTTP/2 and QUIC when establishing the tunnel and checks the authenticated MCP endpoint with JSON-RPC ping. If the ChatGPT plugin dialog itself reports a temporary service error, check [OpenAI Status](https://status.openai.com/) and retry from the same workspace with a current endpoint.

An OpenAI `tunnel_…` ID is a separate option for private ChatGPT or Codex access. It requires a Platform tunnel associated with the target workspace, the applicable permissions, and a running OpenAI `tunnel-client` on a host that can reach the MCP server. See [Secure MCP Tunnel](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels). For a stable HTTPS URL, use the Kingartstudio relay or a managed tunnel.

To bundle Cloudflared, use Go 1.24.11 and run `tools/android/build-kingart-cloudflared.sh <abi>` for each desired ABI. Then set `KINGART_WITH_CLOUDFLARED=1` when packaging the APK. The build pins Cloudflared to a specific upstream revision and packages it as an Android PIE executable in the installer's native library directory. This increases the APK size. The regular APK can still be built without the executable.

## Android downloads

Use the smallest APK that matches your device. The universal APK is available for devices whose architecture is unknown. All builds require Android 8.0 (API 26) or newer.

| APK architecture | Use on |
| --- | --- |
| `arm64-v8a` | 64-bit ARM phones and tablets |
| `armeabi-v7a` | 32-bit ARM phones and tablets |
| `x86_64` | 64-bit Intel emulators and Android devices |
| `x86` | 32-bit Intel emulators and Android devices |

The 32-bit builds use the Luau interpreter. The 64-bit builds also support Luau native code. [View releases](https://github.com/fareezcen/Kingartstudio-LITE/releases).

## Build and sign an APK

Use Linux x86-64, Rust stable, Android NDK r29, SDK Platform 33, Build Tools 35.0.0, JDK 17+, and Python with PyYAML. Install the Rust target for each ABI you build. Set `ANDROID_HOME`, `ANDROID_NDK_HOME`, `KINGART_KEYSTORE`, and `KINGART_KEYSTORE_PASSWORD`, then run one of these commands:

```sh
tools/android/build-kingartstudio.sh arm64-v8a
tools/android/build-kingartstudio.sh armeabi-v7a
tools/android/build-kingartstudio.sh x86_64
tools/android/build-kingartstudio.sh x86
tools/android/build-kingartstudio.sh arm64-v8a armeabi-v7a x86_64 x86
```

Single-ABI builds write `target/kingartstudio-<abi>.apk`. Multiple ABIs produce `target/kingartstudio-universal.apk`. Set `KINGART_OUTPUT` to change the path. GitHub Actions builds the four native libraries as separate artifacts. To package those libraries without rebuilding, place each artifact's `librustudio_android.so` under its ABI in `target/kingart-native/` and set `KINGART_USE_PREBUILT=1`. Keep the same signing key when making updates for existing installations.

For a hosted release, set `KINGART_RELAY_URL=https://relay.example.com` before building, or set the same repository variable in GitHub Actions. This pre-fills the relay origin on the phone. Each installation still creates its own private setup link. Blank builds allow the owner to enter an origin later.

The upstream project is [GoyDevv/Rustudio-Android](https://github.com/GoyDevv/Rustudio-Android). Kingartstudio inherits its GPL-3.0-only license. The original Rustudio documentation follows.

---

<div align="center">


<p align="center">
  <img src="assets/icons/rustudio-256.png" width="128" alt="rustudio icon">
</p>

<h1 align="center">rustudio (Android)</h1>

<p align="center">
  <a href="https://discord.gg/8EX6cpgsRx"><img src="https://img.shields.io/badge/Discord-join%20the%20server-5865F2?logo=discord&logoColor=white" alt="Join the rustudio Discord"></a>
</p>

> Thanks to https://github.com/rippelz/ for his awesome re work in Pc. please check out his repo and support him too, He is bringing it to iOS https://github.com/rustudio-org/rustudio/

**A native Android Roblox Studio, written in Rust.** Open, edit and save
Roblox places, press Play and run them with real Luau, physics, characters,
touch controls, and GUIs, directly on your Android device.


Rustudio is very much a beta/prototype on Android, but provides a portable Roblox Studio experience in your pocket.

![Editing a place in rustudio on Android](docs/images/android-editor.jpg)

![Playing a test place in rustudio](docs/images/play.png)

> Contributions are super welcome — **please read [CONTRIBUTING.md](CONTRIBUTING.md) before contributing** so your PR follows our architecture, mobile rules, and test checklist. Come hang out, ask for help or report bugs on the [Discord](https://discord.gg/8EX6cpgsRx).

## Features

- **Android Mobile UI (`com.logosforgestudios.rustudio`):** Native Vulkan/GLES3 mobile build with touch-friendly floating collapsible panels for Explorer, Properties, Output, and Toolbox.
- **Touch Controls:** Edit-mode virtual joystick, touch-look camera controls, and pinch-to-zoom gestures with clean multi-touch isolation so UI panels never leak into 3D navigation.
- **Graphics & Performance:** Full user-controlled graphics settings with native Vulkan 1.1+ and OpenGL ES 3.0+ backends, tile-memory optimized render passes, SSAO, shadows, and a live performance overlay (see [docs/ANDROID.md](docs/ANDROID.md)).
- **Editor:** Explorer, Properties, Output, script tabs, move/scale/rotate tools with drag duplication and selection rotation, pop-out panels, terrain brushes, threaded generation, and undo/redo.
- **Files:** `.rbxl` / `.rbxlx` places and `.rbxm` / `.rbxmx` models, plus project folders (`*.project.json` with Rojo/Argon sync rules, `sourcemap.json`).
- **Roblox Destinations:** Save to Roblox As and Publish As using your signed-in account. Browse personal, shared and group experiences in a searchable grid.
- **Toolbox & Plugins:** Search the Creator Store, your Inventory, Recent, and Creations; insert models, meshes, images, audio, and run Roblox Studio plugins.
- **Play / Run:** Run places with separate server and client, remotes, physics solver, R15/R6 characters with climbing and held jump, sounds, tweens, and 2D/3D GUIs.
- **Luau:** Real Luau VM with extensive engine API coverage (see [docs/ENGINE-GAPS.md](docs/ENGINE-GAPS.md)).
- **Roblox Account:** Open your cloud places, load assets and avatars, use DataStores, and join Team Create sessions.

## Download & Install

Prebuilt APKs are available on the [Releases page](https://github.com/GoyDevv/Rustudio-Android/releases). The universal APK carries `arm64-v8a` (64-bit phones and tablets), `armeabi-v7a` (32-bit ARM devices), `x86_64` (emulators and Chromebooks) and `x86` (32-bit x86 emulators and devices); Android installs the best match for the device.

### Installing the APK

- **On Device:** Download `rustudio-android-arm64-v8a.apk` to your phone or tablet and open it to install.
- **Via ADB:**
  ```bash
  adb install rustudio-android-arm64-v8a.apk
  ```
- For Android emulators on PC, install `rustudio-android-x86_64.apk` (or the universal APK, which also covers 32-bit `x86` images).


### Building from Source

To build the Android APK from source, you need a stable Rust toolchain (1.95+) and Android NDK/SDK setup:

```bash
# Add Android target
rustup target add aarch64-linux-android

# Install xbuild
cargo install xbuild

# Build release APK
CARGO_PROFILE_RELEASE_LTO=thin x build -p rustudio-android --platform android --arch arm64 --format apk --release
```

xbuild builds `arm64` and `x64` only. The 32-bit libraries (`armeabi-v7a`, `x86`) are built with the NDK directly and added to that APK:

```bash
export ANDROID_NDK_HOME=/path/to/android-ndk
APK=target/x/release/android/rustudio-android.apk tools/android/build-32bit.sh armeabi-v7a x86
```

The script writes `librustudio_android.so` for each ABI under `target/android-32bit/<abi>/` and, with `APK` set, a `*-multiabi-unsigned.apk` that still has to be zip-aligned and signed ([docs/ANDROID.md](docs/ANDROID.md)).

Detailed instructions for Android NDK/SDK setup, touch input architecture, and device debugging can be found in [docs/ANDROID.md](docs/ANDROID.md).

## Platforms

| Platform | Target Architecture | Graphics API | Status |
|---|---|---|---|
| Android Physical Devices | `arm64-v8a` | Vulkan 1.1+ / OpenGL ES 3.0+ | Supported |
| Android Physical Devices (32-bit) | `armeabi-v7a` | Vulkan 1.1+ / OpenGL ES 3.0+ | Supported (no Turnip/PanVK driver swap, no Luau native code) |
| Android Emulator | `x86_64` | Vulkan / OpenGL ES 3.0+ | Supported |
| Android Emulator / Devices (32-bit) | `x86` | Vulkan / OpenGL ES 3.0+ | Supported (no Luau native code) |

## Signing in

Everything works signed out. To open your cloud places or load private assets, sign in with your Roblox session: tap the account button at the top right and choose **Sign in with your browser** (rustudio displays a code that you confirm on roblox.com in your mobile browser) or supply a `.ROBLOSECURITY` cookie. Details are in [docs/AUTH.md](docs/AUTH.md).

## Credits & Acknowledgements

- See [CREDITS.md](CREDITS.md) for full asset attributions, licenses, and vendored crate references.

## Contributing

Interested in contributing? **Please read [CONTRIBUTING.md](CONTRIBUTING.md) first** — it covers Android build setup, mobile engineering rules, required test checklists, and pull request guidelines.

## Docs

- [docs/ANDROID.md](docs/ANDROID.md): Android build, touch controls, and mobile architecture.
- [CONTRIBUTING.md](CONTRIBUTING.md): How to contribute, mobile/graphics rules, and PR checklist.
- [docs/DEVELOPING.md](docs/DEVELOPING.md): Workspace layout, command-line options, and tests.
- [docs/MECHANICS.md](docs/MECHANICS.md): Every tuning number and where it comes from.
- [docs/ENGINE-GAPS.md](docs/ENGINE-GAPS.md): Missing Luau engine API tracker.
- [docs/TEAMCREATE.md](docs/TEAMCREATE.md): Team Create protocol and networking.

## Roblox Terms of Use & Compliance Policy

We strictly respect Roblox's Terms of Use and **do not tolerate** rule-breaking, unauthorized live-server Roblox clients, game ripping (`saveinstance`), or anti-cheat/DRM circumvention. This repository is strictly for legitimate local editing, local Play testing, and authorized Roblox Cloud / Team Create workflows. We do not support or associate with forks or contributors that violate Roblox's Terms of Use.

## Not affiliated with Roblox

rustudio is an independent project. It is not made, endorsed or supported by Roblox Corporation. "Roblox" and "Roblox Studio" are trademarks of Roblox Corporation.

This repository doesn't redistribute Roblox Studio or its content. Studio's built-in content (fonts, textures, avatar parts, `ReflectionMetadata.xml`) is downloaded from Roblox's CDN on first launch and is never redistributed here.

## License

GNU General Public License v3.0 (`GPL-3.0-only`, see [LICENSE](LICENSE)), matching upstream [rustudio-org/rustudio](https://github.com/rustudio-org/rustudio). **Rustudio-Android is not dual-licensed under MIT**: all Rustudio-Android modifications, Android port code, and distributed builds are governed strictly by `GPL-3.0-only`. [LICENSE-MIT](LICENSE-MIT) is retained solely to satisfy the original upstream MIT copyright and permission notice requirement for the pre-fork baseline; vendored crates in `vendor/` keep their own licenses.
