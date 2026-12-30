# Builds the helpers and Edge Touch Fix, and packs the widgets. Everything ends up in dist\.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null

# With the GNU toolchain, use the linker that comes with Rust: the MSYS2 one can make programs that crash at start.
# Its dlltool cannot run without an assembler, so that one does come from MSYS2.
if ((& rustc -vV) -match '^host: x86_64-pc-windows-gnu$') {
    $env:PATH += ';C:\msys64\mingw64\bin'
    $dlltool = Get-Command dlltool.exe -ErrorAction SilentlyContinue
    if (-not $dlltool) { throw 'The GNU toolchain needs dlltool from MSYS2 (mingw-w64-x86_64-binutils). The MSVC toolchain needs nothing extra.' }
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = Join-Path (& rustc --print sysroot) 'lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained\x86_64-w64-mingw32-gcc.exe'
    $env:CARGO_ENCODED_RUSTFLAGS = @('-Clink-self-contained=yes', "-Cdlltool=$($dlltool.Source)", '-Ctarget-feature=+crt-static') -join [char]0x1f
}

Push-Location $root
try {
    cargo build --release --locked --workspace --exclude app-dock-helper --exclude game-deck-helper
    if ($LASTEXITCODE) { throw 'The build failed.' }
    cargo build --profile release-unwind --locked -p app-dock-helper -p game-deck-helper
    if ($LASTEXITCODE) { throw 'The build failed.' }
} finally { Pop-Location }

foreach ($exe in 'AudioDeckHelper', 'ai-chat-helper', 'discord-helper', 'mail-brief-helper', 'edge-touch-fix') { Copy-Item "$root\target\release\$exe.exe" $dist -Force }
foreach ($exe in 'app-dock-helper', 'game-deck-helper') { Copy-Item "$root\target\release-unwind\$exe.exe" $dist -Force }

# AI Chat, App Dock and Mail Brief are left out: their widgets carry a private key, so install.ps1 packs them on your PC.
foreach ($w in 'audio-deck', 'discord-helper', 'game-deck', 'art-mode', 'wootility', 'weather-clock') { & "$PSScriptRoot\pack.ps1" "$root\widgets\$w" "$dist\$w.icuewidget" }
