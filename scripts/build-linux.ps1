# Cross-compile a fully static Linux x86-64 binary from Windows.
#
# No WSL, Docker, MinGW or musl-gcc needed: Rust ships the musl target's libc
# and startup objects, and its bundled rust-lld can link them.
#
# Usage:  powershell -ExecutionPolicy Bypass -File scripts\build-linux.ps1

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

rustup target add x86_64-unknown-linux-musl

$sysroot = (rustc --print sysroot).Trim()
$hostTriple = ((rustc -vV | Select-String '^host:').Line -split ':\s+', 2)[1].Trim()
$lld = Join-Path $sysroot "lib\rustlib\$hostTriple\bin\rust-lld.exe"
if (-not (Test-Path $lld)) {
    throw "rust-lld not found at $lld"
}
$env:CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER = $lld

cargo build --release --target x86_64-unknown-linux-musl --manifest-path (Join-Path $root 'Cargo.toml')

$out = Join-Path $root 'target\x86_64-unknown-linux-musl\release\starcli'
Write-Host "Built static Linux binary: $out"
