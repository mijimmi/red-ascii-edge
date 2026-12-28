# Puts the built programs in place, starts them and adds them to Startup. Run build.ps1 first.
#   install.ps1                               everything
#   install.ps1 -Only app-dock,edge-touch-fix just these
#   install.ps1 -Voice                        also sets up voice input for AI Chat (needs Python, downloads Whisper)
#   install.ps1 -LinkAntigravity              also lets AI Chat write into chats open in the Antigravity app
#   install.ps1 -NoStart                      only copies files
param(
    [ValidateSet('audio-deck', 'ai-chat', 'discord', 'app-dock', 'edge-touch-fix')]
    [string[]]$Only = @('audio-deck', 'ai-chat', 'discord', 'app-dock', 'edge-touch-fix'),
    [switch]$Voice, [switch]$LinkAntigravity, [switch]$NoStart
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$dist = Join-Path $root 'dist'

function Install-Program($Exe, $Folder, $Shortcut, [switch]$CanQuit) {
    $to = Join-Path $Folder $Exe
    if (-not (Test-Path "$dist\$Exe")) { throw "dist\$Exe is missing. Run scripts\build.ps1 first." }
    New-Item -ItemType Directory -Force $Folder | Out-Null
    $running = @(Get-Process | Where-Object { $_.Path -eq $to })
    if ($running -and $CanQuit) { & $to --quit; $running | ForEach-Object { $_.WaitForExit(3000) | Out-Null } }
    $running | Where-Object { -not $_.HasExited } | ForEach-Object { $_.Kill(); $_.WaitForExit(5000) | Out-Null }
    Copy-Item "$dist\$Exe" $to -Force
    if ($NoStart) { return }
    if ($Shortcut) {
        $link = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path ([Environment]::GetFolderPath('Startup')) "$Shortcut.lnk"))
        $link.TargetPath = $to; $link.WorkingDirectory = $Folder; $link.Save()
    }
    explorer.exe $to # started by Explorer, so it never inherits administrator rights
}
function New-Code($Letters, $Length) {
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create(); $b = New-Object byte[] 1; $out = ''
    while ($out.Length -lt $Length) { $rng.GetBytes($b); if ($b[0] -lt 256 - 256 % $Letters.Length) { $out += $Letters[$b[0] % $Letters.Length] } }
    $out
}
function Save-Json($File, $Value) { [IO.File]::WriteAllText($File, ($Value | ConvertTo-Json)) } # no BOM

if ($Only -contains 'audio-deck') {
    Install-Program 'AudioDeckHelper.exe' "$env:LOCALAPPDATA\AudioDeck"
    'Audio Deck: right-click its tray icon to connect Spotify or start it with Windows.'
}

if ($Only -contains 'ai-chat') {
    $to = "$env:USERPROFILE\icue-ai-chat"
    New-Item -ItemType Directory -Force "$to\bridge" | Out-Null
    if (-not (Test-Path "$to\config.json")) { Save-Json "$to\config.json" @{ token = New-Code '0123456789abcdef' 48 } }
    $token = (Get-Content "$to\config.json" -Raw | ConvertFrom-Json).token
    Copy-Item "$root\widgets\ai-chat\*" (New-Item -ItemType Directory -Force "$to\widget") -Recurse -Force
    Copy-Item "$root\helpers\ai-chat\voice.py" "$to\bridge" -Force

    $build = Join-Path ([IO.Path]::GetTempPath()) "ai-chat-$PID"
    Copy-Item "$root\widgets\ai-chat" $build -Recurse
    try {
        [IO.File]::WriteAllText("$build\scripts\config.js", "window.AICHAT = { base: `"http://127.0.0.1:47850`", token: `"$token`" };`n")
        & "$PSScriptRoot\pack.ps1" $build "$to\AIChat.icuewidget"
    } finally { Remove-Item $build -Recurse -Force }

    if ($Voice) {
        python -m venv "$to\.venv"
        & "$to\.venv\Scripts\python.exe" -m pip install --quiet faster-whisper sounddevice numpy
        if (-not $LASTEXITCODE) { & "$to\.venv\Scripts\python.exe" -c "import sys; from faster_whisper import WhisperModel; WhisperModel('base.en', device='cpu', compute_type='int8', download_root=sys.argv[1])" "$to\models" }
        if ($LASTEXITCODE) { throw 'Voice input could not be installed.' }
    }
    if ($LinkAntigravity) {
        $side = "$env:USERPROFILE\.gemini\config\sidecars\ai-chat-link"
        New-Item -ItemType Directory -Force $side | Out-Null
        Save-Json "$side\sidecar.json" ([ordered]@{ display_name = 'AI Chat Link'; description = 'Lets the iCUE AI Chat widget on this PC send your messages to Antigravity chats.'; command = "$to\ai-chat-helper.exe"; args = @('link'); restart_policy = 'always' })
    }
    Install-Program 'ai-chat-helper.exe' $to 'AI Chat Helper'
    "AI Chat: import $to\AIChat.icuewidget in iCUE. Keep that file private, it holds your pairing token."
}

if ($Only -contains 'discord') {
    $to = "$env:USERPROFILE\.discord-helper"
    New-Item -ItemType Directory -Force $to | Out-Null
    if (-not (Test-Path "$to\config.json")) {
        do { $id = (Read-Host 'Application ID from https://discord.com/developers/applications').Trim() } until ($id -match '^\d{17,20}$')
        $code = (New-Code 'ABCDEFGHJKMNPQRSTUVWXYZ23456789' 12) -replace '(.{4})(?=.)', '$1-'
        Save-Json "$to\config.json" @{ clientId = $id; pairingCode = $code }
    }
    Install-Program 'discord-helper.exe' $to 'Discord Helper'
    "Discord Helper: paste this pairing code into the widget's settings: " + (Get-Content "$to\config.json" -Raw | ConvertFrom-Json).pairingCode
}

if ($Only -contains 'app-dock') {
    $to = "$env:USERPROFILE\icue-app-dock"
    Copy-Item "$root\widgets\app-dock\*" (New-Item -ItemType Directory -Force "$to\widget") -Recurse -Force
    Install-Program 'app-dock-helper.exe' $to 'App Dock Helper' -CanQuit
}
if ($Only -contains 'edge-touch-fix') { Install-Program 'edge-touch-fix.exe' "$env:USERPROFILE\EdgeTouchFix" 'Edge Touch Fix' -CanQuit }
