param([switch]$Release)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs = & $vswhere -latest -products '*' -property installationPath
if (!$vs) { throw 'Visual Studio C++ Build Tools is required.' }
$cmakeRoot = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake'
$env:PATH = "$cmakeRoot\CMake\bin;$cmakeRoot\Ninja;$env:PATH"
$env:CEF_PATH = Join-Path $env:LOCALAPPDATA 'aibro\cef'
npm ci --prefix terminal --ignore-scripts
if ($LASTEXITCODE) { throw 'Terminal assets failed.' }
if ($Release) { cargo run --locked --bin bundle -- --release }
else { cargo run --locked --bin bundle }
if ($LASTEXITCODE) { throw 'Build failed.' }
& .\terminal\node_modules\rcedit\bin\rcedit-x64.exe target/bundle/aibro.exe --set-icon assets/aibro.ico
if ($LASTEXITCODE) { throw 'Could not embed Aibro icon.' }
rustc --edition 2024 -C target-feature=+crt-static -C opt-level=s scripts/start.rs -o target/bundle/Aibro-Start.exe
if ($LASTEXITCODE) { throw 'Runtime-check launcher build failed.' }
& .\terminal\node_modules\rcedit\bin\rcedit-x64.exe target/bundle/Aibro-Start.exe --set-icon assets/aibro.ico
if ($LASTEXITCODE) { throw 'Could not embed launcher icon.' }
if ($Release) { cargo build --locked --release --bin aibro-agent; $profile = 'release' }
else { cargo build --locked --bin aibro-agent; $profile = 'debug' }
if ($LASTEXITCODE) { throw 'Agent build failed.' }
Copy-Item -LiteralPath "target/$profile/aibro-agent.exe" -Destination 'target/bundle/aibro-agent.exe' -Force
New-Item -ItemType Directory -Force 'target/bundle/third_party/cef-rs' | Out-Null
Copy-Item -Path 'third_party/cef-rs/LICENSE-*' -Destination 'target/bundle/third_party/cef-rs' -Force
Copy-Item -LiteralPath 'LICENSE-MIT','LICENSE-APACHE' -Destination 'target/bundle' -Force

foreach ($package in @('xterm','addon-fit')) {
    Copy-Item -LiteralPath "terminal/node_modules/@xterm/$package/LICENSE" -Destination "target/bundle/third_party/$package-LICENSE" -Force
}
