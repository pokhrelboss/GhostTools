param([switch]$Test, [switch]$Online)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$vc = Get-ChildItem "$env:ProgramFiles\Microsoft Visual Studio\*\*\VC\Tools\MSVC\*", "${env:ProgramFiles(x86)}\Microsoft Visual Studio\*\*\VC\Tools\MSVC\*" -Directory -ErrorAction SilentlyContinue |
    Where-Object { Test-Path (Join-Path $_.FullName 'bin\Hostx64\x64\link.exe') } |
    Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty FullName
$sdk = "${env:ProgramFiles(x86)}\Windows Kits\10"
$ver = Get-ChildItem "$sdk\Lib" -Directory |
    Where-Object { Test-Path (Join-Path $_.FullName 'um\x64\kernel32.lib') } |
    Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty Name
if ($vc -and $ver) {
    $env:Path="$vc\bin\Hostx64\x64;$sdk\bin\$ver\x64;$env:Path"
    $env:LIB="$vc\lib\x64;$sdk\Lib\$ver\um\x64;$sdk\Lib\$ver\ucrt\x64"
    $env:INCLUDE="$vc\include;$sdk\Include\$ver\ucrt;$sdk\Include\$ver\um;$sdk\Include\$ver\shared;$sdk\Include\$ver\winrt"
}
# cargo writes progress to stderr. Windows PowerShell 5.1 would treat that as a fatal error.
$ErrorActionPreference = 'Continue'
# Hide local source paths embedded in Rust panic locations and debug data.
# Cargo uses ASCII unit separators here, so paths containing spaces stay intact.
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
$flags = @()
if ($previousFlags) { $flags += $previousFlags }
elseif ($env:RUSTFLAGS) { $flags += $env:RUSTFLAGS -split ' ' | Where-Object { $_ } }
foreach ($prefix in @($env:USERPROFILE, $env:CARGO_HOME, $env:RUSTUP_HOME, $PSScriptRoot)) {
    if ($prefix) {
        $flags += "--remap-path-prefix=$prefix=/build"
        $flags += "--remap-path-prefix=$($prefix.Replace('\','/'))=/build"
    }
}
try {
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    if ($Test -or $Online) {
        if ($Online) { cargo test --release --locked -- --include-ignored }
        else { cargo test --release --locked }
        if ($LASTEXITCODE -ne 0) { throw 'Testy selhaly.' }
    } else {
        cargo build --release --locked
        if ($LASTEXITCODE -ne 0) { throw 'Sestaveni selhalo.' }
        if (Get-Process -Name GhostTools -ErrorAction SilentlyContinue | Where-Object Path -eq "$PSScriptRoot\GhostTools.exe") {
            throw 'Ukonci GhostTools pres ikonu vedle hodin a spust skript znovu.'
        }
        Copy-Item 'target\release\GhostTools.exe' 'GhostTools.exe' -Force
    }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
}
