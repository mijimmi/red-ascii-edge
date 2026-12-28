# Zips a widget folder into an .icuewidget file. iCUE wants forward slashes in the names, which Compress-Archive does not write.
param([Parameter(Mandatory)][string]$Source, [Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

$root = (Resolve-Path $Source).Path.TrimEnd('\')
$Output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output)
New-Item -ItemType Directory -Force (Split-Path $Output) | Out-Null
if (Test-Path $Output) { Remove-Item -LiteralPath $Output }

$zip = [IO.Compression.ZipFile]::Open($Output, 'Create')
try {
    Get-ChildItem $root -Recurse -File | Where-Object Name -ne 'dev.html' | ForEach-Object {
        $name = $_.FullName.Substring($root.Length + 1).Replace('\', '/')
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $_.FullName, $name) | Out-Null
    }
} finally { $zip.Dispose() }
Write-Host "Packed $Output"
