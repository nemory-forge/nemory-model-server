# Windows development and packaging

## Prerequisites

- Windows x64 with Microsoft Edge WebView2 Runtime for running development builds.
- Node.js 24 with npm, Rust with the `x86_64-pc-windows-msvc` target, Visual Studio C++ Build Tools, and the Windows SDK.
- Python 3.10 or newer for packaging and packaging tests, and PowerShell 7.4 or newer for the installer build script. For the pinned CI tool versions, see the [Windows build workflow](../.github/workflows/windows-build.yml).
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

Build and accept the release locally before pushing it to GitHub. From the repository root, run the same entry point as the Windows runner with PowerShell 7.4 or newer. It checks the source version and both changelogs, downloads the pinned build inputs, runs the test suites, and creates the Windows installer.

```powershell
pwsh -NoProfile -File app/installer/build_windows.ps1
```

Use an empty `build/hosted` output directory for each run. The installer, checksum, and both changelogs are in `build/hosted/artifact`. Test a fresh install, an upgrade, and uninstall in isolation. For changes to model operation, also test the affected profiles and GPU modes with a local server. The default build is a preview. An official release candidate requires the public update key and the `-ReleaseCandidate` switch.

### Package from prepared inputs

Use these steps when the build inputs are already available locally. First run `npm ci` and `npm run build` in `app` as above. Make sure the app, Cargo, and Tauri versions match. Then run this from the repository root in a dedicated PowerShell session with an empty build-output location.

```powershell
$releaseVersion = (Get-Content -LiteralPath app/package.json -Raw | ConvertFrom-Json).version
$buildRoot = Join-Path (Get-Location) 'build'
New-Item -ItemType Directory -Path $buildRoot -Force | Out-Null

$env:NMS_BUILD_VERSION = $releaseVersion

$env:CARGO_TARGET_DIR = Join-Path $buildRoot 'app'
cargo build --locked --release --target x86_64-pc-windows-msvc --manifest-path app/src-tauri/Cargo.toml --bin app --features tauri/custom-protocol
if ($LASTEXITCODE -ne 0) { throw 'App build failed.' }

$env:CARGO_TARGET_DIR = Join-Path $buildRoot 'installer'
cargo build --locked --release --target x86_64-pc-windows-msvc --manifest-path app/src-tauri/Cargo.toml --bin app --features self-installer,tauri/custom-protocol
if ($LASTEXITCODE -ne 0) { throw 'Installer build failed.' }

$env:CARGO_TARGET_DIR = Join-Path $buildRoot 'mdns'
cargo build --locked --release --target x86_64-pc-windows-msvc --manifest-path app/mdns/Cargo.toml
if ($LASTEXITCODE -ne 0) { throw 'mDNS build failed.' }
```

Prepare a directory containing the Windows x64 Node.js binary at `runtime/node.exe` and the matching release's full license at `licenses/Node-LICENSE.txt`. Use the WebView2 installer URL and SHA-256 pinned in the [Windows build entry point](../app/installer/build_windows.ps1). Pass that checksum explicitly to the packaging script. The script generates the frontend and Rust dependency notices and includes them in the installer. Set the input paths and checksum below and make sure `build/package` is available as a new directory. See [Third-party components](THIRD_PARTY.md).

```powershell
$runtimePayload = 'C:\path\to\gateway-payload'
$webViewInstaller = 'C:\path\to\WebView2Installer.exe'
$webViewSha256 = 'SHA256_FROM_WINDOWS_BUILD_SCRIPT'
py -3 app/installer/build_self_setup.py `
  --runtime $runtimePayload `
  --app (Join-Path $buildRoot 'app/x86_64-pc-windows-msvc/release/app.exe') `
  --starter (Join-Path $buildRoot 'installer/x86_64-pc-windows-msvc/release/app.exe') `
  --mdns (Join-Path $buildRoot 'mdns/x86_64-pc-windows-msvc/release/nms-mdns.exe') `
  --webview $webViewInstaller `
  --webview-sha256 $webViewSha256 `
  --output (Join-Path $buildRoot 'package')
```

The resulting executable is `build/package/Nemory-Model-Server-Setup.exe`. Install the llama.cpp runtime for NVIDIA (CUDA) or AMD (Vulkan) separately through the app. The matching graphics drivers are managed separately through Windows. Test install, upgrade, and uninstall in a separate Windows installation before distributing a package.

## Opt-in integration tests

Tests that use a real server, models, or Windows installer fixtures are marked ignored. Set `NMS_TEST_SERVER_ROOT`, `NMS_TEST_MODEL_ROOT`, `NMS_TEST_LAN_ADDRESS`, or `NMS_TEST_TOOLS_ROOT` as required by the test. Use an isolated server for tests that change its configuration or load a model. Set `NMS_LEGACY_GATE_TEST_SECURITY` to a test certificate directory to enable the HTTPS gateway fixtures.

To check Strata's Qwen4 preflight, pass the trusted Strata Control 0.1.89 directory and the Qwen4 profile's exported tokenizer directory. The test uses Strata's mock engine on an isolated loopback port and compares its Chat Completions usage with the tokenizer response. It exercises omitted reasoning and both automatic and forced tool selection with reasoning enabled and disabled.

```powershell
& (Join-Path $control 'python/python.exe') -s -B app/network/strata-token-preflight.test.py $control $tokenizer
```

For live acceptance, use a separate NMS installation, a dedicated HTTPS certificate and API key, and a loaded Qwen4 profile that reports `nmsOperations.exactTokenPreflight: true`. Use a Nemory Code build with the Strata-enabled picker. In each reasoning mode, compare the preflight count with the input usage for both the initial chat request and the follow-up containing the tool call and result. Verify that unloading the model clears the advertised capability. See the [API contract](PROFILE-CONTEXT-API.md#tokenprüfung-und-fähigkeitsangaben) and [Strata compatibility notes](strata-integration.md#tokenprüfung-für-text-chats).

## Signed updates

For an official build, set `NMS_UPDATE_PUBLIC_KEY` to the production **public** update key in the existing Tauri public-key format before running the Cargo commands. The official updater reads [the latest GitHub release manifest](https://github.com/nemory-forge/nemory-model-server/releases/latest/download/latest.json). Publication signs the executable and binds its version in the signed comment. The update feed, package filename, and signer must match the app's configuration. Keep private signing keys and passwords out of the source and build payload. Local test fixtures use a dedicated public verification key and signature.

The standalone installer and the updater use the same executable, named `nemory-model-server_x64-setup.exe` for distribution. Publish it with the German and English release notes for that exact version.

The standalone setup uses its embedded package when updating an existing installation. Publish the detached signature next to each versioned executable as `nemory-model-server_x64-setup.exe.sig`. Setup can also read the signature from `latest.json` if its version and package URL both match the local setup. For an offline update, keep the corresponding `.sig` next to the local executable using the same basename. The installed update key verifies the signature in every case.

## Hosted builds

After local acceptance, push the reviewed source to `main`. Open [Actions → Windows build](https://github.com/nemory-forge/nemory-model-server/actions/workflows/windows-build.yml), select `main`, and choose **Run workflow**. GitHub builds and tests the source again. The run's **Artifacts** section contains the setup executable, `SHA256SUMS.txt`, and both release notes. The workflow takes the version from the checked-out source and keeps artifacts for 14 days.

The default run produces a preview. For acceptance testing of an official build, set the repository Actions variable `NMS_UPDATE_PUBLIC_KEY` to the official public verification key and select **Embed the official update verification key**.

To publish, select **Sign and publish this version to GitHub Releases** on `main`. GitHub uses the installer from that run, verifies its checksum, signs it with Minisign, and verifies the signature against the official public key. It creates a draft for the version's Git tag, uploads the installer, its signature, the checksum, `latest.json`, and both changelogs, then publishes the complete release. The version must be higher than the latest published version.

Set up the GitHub Actions environment `release` once. Restrict its deployment branches to `main`. In that environment, set `NMS_UPDATE_PRIVATE_KEY_B64` to the base64 encoding of the raw Minisign private-key file that matches the public key already distributed in NMS. For an encrypted key, set `NMS_UPDATE_PRIVATE_KEY_PASSWORD` there as well. The Windows build uses the public key. The private key is available in the signing step on the hosted Linux runner.

For existing installations of version 1.0.20 or earlier, download the new Windows installer from GitHub Releases and run it once over the existing installation. Keep the matching `.exe.sig` beside it for an offline upgrade. After the upgrade, the app checks GitHub directly.

After publication, check the release assets, the installer checksum and signature, and the version in the update manifest. Confirm that the previous app version detects the update from GitHub Releases.
