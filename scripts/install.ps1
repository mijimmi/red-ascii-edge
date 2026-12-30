# Puts the built programs in place, starts them and adds them to Startup. Run build.ps1 first.
#   install.ps1                               everything
#   install.ps1 -Only app-dock,edge-touch-fix just these
#   install.ps1 -Voice                        also sets up voice input for AI Chat (needs Python, downloads Whisper)
#   install.ps1 -LinkAntigravity              also lets AI Chat write into chats open in the Antigravity app
#   install.ps1 -NoStart                      only copies files
param(
    [ValidateSet('audio-deck', 'ai-chat', 'discord', 'app-dock', 'game-deck', 'mail-brief', 'edge-touch-fix')]
    [string[]]$Only = @('audio-deck', 'ai-chat', 'discord', 'app-dock', 'game-deck', 'mail-brief', 'edge-touch-fix'),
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
# Packs a widget with this PC's private key in one of its scripts. Never put that key in widgets\.
function Pack-Private($Widget, $Script, $Text, $Output, $Live) {
    $build = Join-Path ([IO.Path]::GetTempPath()) "$Widget-$PID"
    Copy-Item "$root\widgets\$Widget" $build -Recurse
    try {
        [IO.File]::WriteAllText("$build\scripts\$Script", $Text)
        & "$PSScriptRoot\pack.ps1" $build $Output
        # Already imported: iCUE reads the widget from this folder, so it can be updated in place.
        if ($Live -and (Test-Path "$Live\manifest.json")) {
            Copy-Item "$build\*" $Live -Recurse -Force
            "${Widget}: updated in iCUE. Swipe to another Edge page and back to see it, or restart iCUE."
        }
    } finally { Remove-Item $build -Recurse -Force }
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

    Pack-Private 'ai-chat' 'config.js' "window.AICHAT = { base: `"http://127.0.0.1:47850`", token: `"$token`" };`n" "$to\AIChat.icuewidget"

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
    New-Item -ItemType Directory -Force "$to\data" | Out-Null
    if (-not (Test-Path "$to\data\power-key.txt")) { [IO.File]::WriteAllText("$to\data\power-key.txt", (New-Code '0123456789abcdef' 48)) }
    $key = (Get-Content "$to\data\power-key.txt" -Raw).Trim()
    Pack-Private 'app-dock' 'key.js' "window.APPDOCK_KEY = '$key';`n" "$to\AppDock.icuewidget" "$env:APPDATA\Corsair\CUE5\html_widgets\com\local\appdock"
    Install-Program 'app-dock-helper.exe' $to 'App Dock Helper' -CanQuit
    "App Dock: import $to\AppDock.icuewidget in iCUE. Keep that file private, it holds the key for the power buttons."
    'Art Mode and Wootility 80HE use this helper too. Import them from dist\.'
}
if ($Only -contains 'game-deck') {
    $to = "$env:USERPROFILE\icue-game-deck"
    Copy-Item "$root\widgets\game-deck\*" (New-Item -ItemType Directory -Force "$to\widget") -Recurse -Force
    Install-Program 'game-deck-helper.exe' $to 'Game Deck Helper' -CanQuit
}
if ($Only -contains 'mail-brief') {
    $to = "$env:USERPROFILE\icue-mail-brief"
    New-Item -ItemType Directory -Force "$to\brief" | Out-Null
    if (-not (Test-Path "$to\config.json")) { Save-Json "$to\config.json" @{ token = New-Code '0123456789abcdef' 48 } }
    $token = (Get-Content "$to\config.json" -Raw | ConvertFrom-Json).token
    Pack-Private 'mail-brief' 'config.js' "window.MAILBRIEF = { base: `"http://127.0.0.1:47860`", token: `"$token`" };`n" "$to\MailBrief.icuewidget" "$env:APPDATA\Corsair\CUE5\html_widgets\com\local\mailbrief"

    # The automation is only written once, so changes you make to it in Antigravity stay. Delete its folder to get the original back.
    $side = "$env:USERPROFILE\.gemini\config\sidecars\mail-brief"
    if (-not (Test-Path "$side\sidecar.json")) {
        New-Item -ItemType Directory -Force $side | Out-Null
        $zone = [Windows.Globalization.Calendar, Windows.Globalization, ContentType = WindowsRuntime]::new().GetTimeZone()
        $prompt = [IO.File]::ReadAllText("$root\helpers\mail-brief\prompt.md").Replace('{{FILE}}', "$to\brief\brief.json")
        # Only reading, with an optional account in front and nothing chained behind. A plain command(gmail readonly) rule does not match.
        $read = 'command(regex:^(\$env:AGY_ACCOUNT = "[A-Za-z0-9@._+-]+"; )?gmail (--version|readonly (search|get) [^;|&`$()<>\r\n]+)$)'
        Save-Json "$side\sidecar.json" ([ordered]@{
            builtin = 'schedule'; args = @("CRON_TZ=$zone 0 8,20 * * *", 'agentapi', 'new-conversation', '--', $prompt); restart_policy = 'always'
            display_name = 'Mail Brief'; description = 'Every day at 8:00 and 20:00, lists the important mail from your Gmail accounts for the Mail Brief widget.'
            agent_permissions = @{ access_grants = @($read, "write_file($to\brief)") }
        })
    }
    Install-Program 'mail-brief-helper.exe' $to 'Mail Brief Helper'
    "Mail Brief: import $to\MailBrief.icuewidget in iCUE. Keep that file private, it holds your pairing token."
    'Mail Brief: in Antigravity, sign in to the Gmail plugin, then turn on "Mail Brief" under Automations.'
}
if ($Only -contains 'edge-touch-fix') { Install-Program 'edge-touch-fix.exe' "$env:USERPROFILE\EdgeTouchFix" 'Edge Touch Fix' -CanQuit }
