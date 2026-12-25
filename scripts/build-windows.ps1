$ErrorActionPreference = "Stop"
$cargoBin = "$env:USERPROFILE\.cargo\bin"
if (Test-Path $cargoBin) {
    $env:PATH = "$cargoBin;$env:PATH"
}

Write-Host "==> Running unit tests..."
cargo test --target x86_64-pc-windows-gnullvm

Write-Host "==> Building Windows release executable..."
cargo build --release --target x86_64-pc-windows-gnullvm

$exe = "target\x86_64-pc-windows-gnullvm\release\rustsnip.exe"
Get-Item $exe | Select-Object FullName, Length, LastWriteTime
