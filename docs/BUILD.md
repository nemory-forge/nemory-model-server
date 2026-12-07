# Windows development and packaging

## Prerequisites

- Windows x64 with Microsoft Edge WebView2 Runtime for running development builds.
- Node.js 24 with npm.
- Rust stable with the `x86_64-pc-windows-msvc` target, Visual Studio C++ Build Tools, and the Windows SDK.
- Python 3.10 or newer for packaging and packaging tests.
- [cargo-about 0.9.3](https://github.com/EmbarkStudios/cargo-about/releases/tag/0.9.3) to generate the Rust dependency licenses for the installer. Put `cargo-about.exe` on PATH or pass its path as `--cargo-about` when packaging.

Run the commands in PowerShell. Start at the repository root. The following commands run the UI build and tests that do not require a model server.

```powershell
Set-Location app
npm ci
npm run build
npm test
npm run test:gateway
py -3 -m unittest discover -s installer -p 'test_self*.py'
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib -- --test-threads=1
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib --features self-installer -- --test-threads=1
cargo test --locked --manifest-path mdns/Cargo.toml
```

The Rust app tests use the library target and run sequentially because they share process-wide state. The installer executable requests elevation during manual acceptance tests.

The Rust and gateway suites mark some tests as requiring a dedicated Windows acceptance installation or other local fixtures. Leave those tests disabled when developing against a live server. Run `npm run tauri -- dev` from `app` for the interactive developer build.

## Build the installer

These steps use the project's Windows installer. From the repository root, first run `npm ci` and `npm run build` in `app` as above. Then run this from the repository root in a dedicated PowerShell session. Set the release version and choose an empty build-output location.

```powershell
$releaseVersion = '1.0.20'
$buildRoot = Join-Path (Get-Location) 'build'
New-Item -ItemType Directory -Path $buildRoot -Force | Out-Null

$env:NMS_BUILD_VERSION = $releaseVersion
$env:TAURI_CONFIG = @{ version = $releaseVersion } | ConvertTo-Json -Compress

$env:CARGO_TARGET_DIR = Join-Path $buildRoot 'app'
cargo build --locked --release --target x86_64-pc-windows-msvc --manifest-path app/src-tauri/Cargo.toml --features tauri/custom-protocol
if ($LASTEXITCODE -ne 0) { throw 'App build failed.' }

$env:CARGO_TARGET_DIR = Join-Path $buildRoot 'installer'
cargo build --locked --release --target x86_64-pc-windows-msvc --manifest-path app/src-tauri/Cargo.toml --features self-installer,tauri/custom-protocol
if ($LASTEXITCODE -ne 0) { throw 'Installer build failed.' }

$env:CARGO_TARGET_DIR = Join-Path $buildRoot 'mdns'
cargo build --locked --release --target x86_64-pc-windows-msvc --manifest-path app/mdns/Cargo.toml
if ($LASTEXITCODE -ne 0) { throw 'mDNS build failed.' }
```

Prepare a directory containing the Windows x64 Node.js binary at `runtime/node.exe` and the matching release's full license at `licenses/Node-LICENSE.txt`. Obtain the Windows x64 WebView2 installer with the SHA-256 pinned in [the packaging script](../app/installer/build_self_setup.py). The packaging script reads the frontend notices from the dependencies installed by `npm ci`, generates the Rust notices from the pinned Cargo dependencies and includes all three reports in the installer. Set the next two variables to your input paths and make sure `build/package` does not exist before packaging. See [Third-party components](THIRD_PARTY.md).

```powershell
$runtimePayload = 'C:\path\to\gateway-payload'
$webViewInstaller = 'C:\path\to\WebView2Installer.exe'
py -3 app/installer/build_self_setup.py `
  --runtime $runtimePayload `
  --app (Join-Path $buildRoot 'app/x86_64-pc-windows-msvc/release/app.exe') `
  --starter (Join-Path $buildRoot 'installer/x86_64-pc-windows-msvc/release/app.exe') `
  --mdns (Join-Path $buildRoot 'mdns/x86_64-pc-windows-msvc/release/nms-mdns.exe') `
  --webview $webViewInstaller `
  --output (Join-Path $buildRoot 'package')
```

The resulting executable is `build/package/Nemory-Model-Server-Setup.exe`. Install the llama.cpp runtime for NVIDIA (CUDA) or AMD (Vulkan) separately through the app. The matching graphics drivers are managed separately through Windows. Test install, upgrade, and uninstall in a separate Windows installation before distributing a package.

## Signed updates

For an official build, set `NMS_UPDATE_PUBLIC_KEY` to the production **public** update key before running the Cargo commands. The official updater uses the HTTPS feed defined in `app/src-tauri/src/app_updates.rs`. Publication signs the executable and binds its version in the signed comment. The update feed, package filename, and signer must match the app's configuration. Keep private signing keys and passwords outside this repository and the build payload. Local test fixtures use a dedicated public verification key and signature.

The standalone installer and the updater use the same executable, named `nemory-model-server_x64-setup.exe` for distribution. Publish it with the German and English release notes for that exact version.

The standalone setup uses its embedded package when updating an existing installation. Publish the detached signature next to each versioned executable as `nemory-model-server_x64-setup.exe.sig`. Setup can also read the signature from `latest.json` if its version and package URL both match the local setup. For an offline update, keep the corresponding `.sig` next to the local executable using the same basename. The installed update key verifies the signature in every case.

## Hosted builds

The same packaging steps can run on GitHub Actions with a GitHub-hosted Windows x64 runner. A future workflow can upload the installer, checksum, and both release notes as a versioned artifact. The release publisher can fetch that artifact for signing after approval. Keep the local build available for testing on actual GPUs.
