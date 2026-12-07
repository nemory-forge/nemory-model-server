#requires -Version 7.4
[CmdletBinding()]
param([switch]$ReleaseCandidate)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
Set-Location -LiteralPath $repo

$version = (Get-Content -LiteralPath app/package.json -Raw | ConvertFrom-Json).version
if ($version -notmatch '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$') {
    throw "Invalid release version: $version"
}
$cargoVersion = (Select-String -LiteralPath app/src-tauri/Cargo.toml -Pattern '^version = "' | Select-Object -First 1).Line
if ($cargoVersion -ne "version = `"$version`"") { throw 'Rust app and frontend versions differ.' }
$tauri = Get-Content -LiteralPath app/src-tauri/tauri.conf.json -Raw | ConvertFrom-Json
if ($tauri.version -ne $version) { throw 'Tauri and app versions differ.' }
$notes = @("docs/releases/notes-$version.de.txt", "docs/releases/notes-$version.en.txt")
foreach ($file in $notes) {
    if ([string]::IsNullOrWhiteSpace((Get-Content -LiteralPath $file -Raw))) { throw "Release notes are empty: $file" }
}
if ($ReleaseCandidate) {
    $key = $env:NMS_UPDATE_PUBLIC_KEY
    $testKey = Get-Content -LiteralPath app/src-tauri/tests/fixtures/update-test.pub -Raw
    if ([string]::IsNullOrWhiteSpace($key) -or $key.Trim() -eq $testKey.Trim()) {
        throw 'A release candidate requires the official NMS_UPDATE_PUBLIC_KEY.'
    }
    $decodedKey = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($key))
    if ($decodedKey -notmatch '(?m)^RW[A-Za-z0-9+/=]+\r?$') {
        throw 'NMS_UPDATE_PUBLIC_KEY must contain a Tauri update public key.'
    }
} else {
    Remove-Item Env:NMS_UPDATE_PUBLIC_KEY -ErrorAction SilentlyContinue
}

$root = Join-Path $repo 'build/hosted'
if (Test-Path -LiteralPath $root) { throw "Build output already exists: $root" }
$inputs = New-Item -ItemType Directory -Path (Join-Path $root 'inputs')
$artifact = New-Item -ItemType Directory -Path (Join-Path $root 'artifact')
$runtime = New-Item -ItemType Directory -Path (Join-Path $inputs.FullName 'gateway')
$runtimeBin = New-Item -ItemType Directory -Path (Join-Path $runtime.FullName 'runtime')
$licenses = New-Item -ItemType Directory -Path (Join-Path $runtime.FullName 'licenses')

function Get-VerifiedDownload {
    param([string]$Url, [string]$Name, [string]$Sha256)
    $output = Join-Path $inputs.FullName $Name
    curl.exe --fail --silent --show-error --location --retry 3 --proto '=https' --proto-redir '=https' --output $output $Url
    if ((Get-FileHash -LiteralPath $output -Algorithm SHA256).Hash -ne $Sha256) {
        throw "SHA-256 check failed for $Name."
    }
    return $output
}

$nodeName = 'node-v24.22.3-win-x64'
$nodeArchive = Get-VerifiedDownload "https://nodejs.org/dist/v24.22.3/$nodeName.zip" "$nodeName.zip" 'e612af99f626ab415ea225af6bce5c971feb448cb5cae250bb1c3fa50c5f7d9f'
Expand-Archive -LiteralPath $nodeArchive -DestinationPath $inputs.FullName
Copy-Item -LiteralPath (Join-Path $inputs.FullName "$nodeName/node.exe") -Destination $runtimeBin.FullName
Copy-Item -LiteralPath (Join-Path $inputs.FullName "$nodeName/LICENSE") -Destination (Join-Path $licenses.FullName 'Node-LICENSE.txt')

$cargoAboutName = 'cargo-about-0.9.3-x86_64-pc-windows-msvc'
$cargoAboutArchive = Get-VerifiedDownload "https://github.com/EmbarkStudios/cargo-about/releases/download/0.9.3/$cargoAboutName.tar.gz" "$cargoAboutName.tar.gz" '9e2942533ef1c592c4a70bdb384cae1550a3f5fc9ae40379b6662e3d2f16fe02'
tar.exe -xzf $cargoAboutArchive -C $inputs.FullName
$cargoAbout = Join-Path $inputs.FullName "$cargoAboutName/cargo-about.exe"

$webViewHash = 'e5b687c6ac28691e4d367f2f697e702f387cac7d41c3eacb28a81af1661ad81b'
$webView = Get-VerifiedDownload 'https://msedge.sf.dl.delivery.mp.microsoft.com/filestreamingservice/files/c9f98371-ad68-4ab8-b2d1-35c992a924bd/MicrosoftEdgeWebView2RuntimeInstallerX64.exe' 'WebView2Setup.exe' $webViewHash

Push-Location app
try {
    npm.cmd ci
    npm.cmd run build
    npm.cmd test
    npm.cmd run test:gateway
} finally {
    Pop-Location
}
python -m unittest discover -s app/installer -p 'test_self*.py'

$env:NMS_BUILD_VERSION = $version
$env:CARGO_TARGET_DIR = Join-Path $root 'cargo'
$target = 'x86_64-pc-windows-msvc'
$appManifest = 'app/src-tauri/Cargo.toml'
$nativeOutput = Join-Path $env:CARGO_TARGET_DIR "$target/release"
cargo test --locked --release --target $target --manifest-path $appManifest --lib --features self-installer,tauri/custom-protocol -- --test-threads=1
cargo test --locked --release --target $target --manifest-path app/mdns/Cargo.toml
cargo build --locked --release --target $target --manifest-path $appManifest --bin app --features tauri/custom-protocol
$desktop = Join-Path $root 'desktop.exe'
Copy-Item -LiteralPath (Join-Path $nativeOutput 'app.exe') -Destination $desktop
cargo build --locked --release --target $target --manifest-path $appManifest --bin app --features self-installer,tauri/custom-protocol
cargo build --locked --release --target $target --manifest-path app/mdns/Cargo.toml

$package = Join-Path $root 'package'
python app/installer/build_self_setup.py --runtime $runtime.FullName --app $desktop `
    --starter (Join-Path $nativeOutput 'app.exe') --mdns (Join-Path $nativeOutput 'nms-mdns.exe') `
    --webview $webView --webview-sha256 $webViewHash --cargo-about $cargoAbout --output $package

$fileName = 'nemory-model-server_x64-setup.exe'
$setup = Join-Path $artifact.FullName $fileName
Copy-Item -LiteralPath (Join-Path $package 'Nemory-Model-Server-Setup.exe') -Destination $setup
Copy-Item -LiteralPath $notes -Destination $artifact.FullName
$installerHash = (Get-FileHash -LiteralPath $setup -Algorithm SHA256).Hash.ToLowerInvariant()
"$installerHash  $fileName" | Set-Content -LiteralPath (Join-Path $artifact.FullName 'SHA256SUMS.txt') -Encoding ascii
Write-Host "Built $fileName for $version ($installerHash)"
