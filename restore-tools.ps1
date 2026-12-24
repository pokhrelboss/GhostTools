[CmdletBinding(DefaultParameterSetName='Archive')]
param(
    [Parameter(Mandatory=$true, ParameterSetName='Archive', Position=0)][string]$Archive,
    [Parameter(Mandatory=$true, ParameterSetName='Installed')][switch]$Installed
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$root = Join-Path $PSScriptRoot 'tools'
$stage = Join-Path ([System.IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
[void][System.IO.Directory]::CreateDirectory($stage)
try {
    $zip = $null
    if ($Installed) {
        $source = Join-Path $env:LOCALAPPDATA 'Programs\GhostTools\tools'
        if (!(Test-Path -LiteralPath $source -PathType Container)) {throw 'Install GhostTools from the official release first.'}
    } else {
        $zip = [System.IO.Compression.ZipFile]::OpenRead((Get-Item -LiteralPath $Archive).FullName)
    }
    try {
        foreach ($line in Get-Content -LiteralPath (Join-Path $PSScriptRoot 'tools.sha256')) {
            if ($line -notmatch '^([0-9a-f]{64})  ([a-z0-9_-]+\.(dll|exe|onnx))$') { throw 'Invalid manifest' }
            $name = $Matches[2]
            $hash = $Matches[1]
            $target = Join-Path $stage $name
            if ($Installed) {
                [System.IO.File]::Copy((Join-Path $source $name),$target)
            } else {
                $entry = $zip.GetEntry("GhostTools/tools/$name")
                if (!$entry -or $entry.Length -gt 200MB) {throw "Missing or invalid $name"}
                [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$target)
            }
            if ((Get-FileHash -LiteralPath $target).Hash -ne $hash) {throw "Hash mismatch: $name"}
        }
    } finally { if ($zip) { $zip.Dispose() } }
    [void][System.IO.Directory]::CreateDirectory($root)
    foreach ($item in Get-ChildItem -LiteralPath $stage -File) {
        $dest = Join-Path $root $item.Name
        if (Test-Path -LiteralPath $dest) {
            if ((Get-FileHash -LiteralPath $dest).Hash -ne (Get-FileHash -LiteralPath $item.FullName).Hash) {
                throw "Existing file differs. Back it up first: $dest"
            }
        }
    }
    foreach ($item in Get-ChildItem -LiteralPath $stage -File) {
        $dest = Join-Path $root $item.Name
        if (!(Test-Path -LiteralPath $dest)) { [System.IO.File]::Copy($item.FullName,$dest) }
    }
    Write-Output 'GhostTools tools verified.'
} finally {
    foreach ($item in Get-ChildItem -LiteralPath $stage -File) { Remove-Item -LiteralPath $item.FullName }
    [System.IO.Directory]::Delete($stage)
}
