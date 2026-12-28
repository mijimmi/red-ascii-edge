# Xeneon Edge Widgets

Five touch widgets for the Corsair Xeneon Edge, drawn in red and black ASCII, and a small program that stops the touch
screen from pulling you out of your game.

![Audio Deck](docs/audio-deck.png)

| Widget | What it does | Helper |
| --- | --- | --- |
| **Audio Deck** | Media player with a volume slider for every app, your Spotify library, timed lyrics and an output switcher | `AudioDeckHelper.exe` |
| **AI Chat** | Talk to Claude and Antigravity models by text or voice, and answer chats that are open in their desktop apps | `ai-chat-helper.exe` |
| **Discord Helper** | See who is talking, mute, deafen, hang up, switch channels and read pings | `discord-helper.exe` |
| **App Dock** | Switch, launch, minimize and snap windows with one tap | `app-dock-helper.exe` |
| **Weather & Clock** | ASCII clock, live weather with moving rain and snow, hourly and 5-day forecast, world time zones | none |

**Edge Touch Fix** is separate from the widgets. Touching the Edge normally moves your cursor there and takes focus away
from the game on your main screen. This puts both back straight away.

## Screenshots

These use made-up data.

![AI Chat](docs/ai-chat.png)
![Discord Helper](docs/discord-helper.png)
![App Dock](docs/app-dock.png)
![Weather & Clock](docs/weather-clock.png)

## How it works

iCUE widgets are web pages, so on their own they can't change an app's volume or bring a window to the front. Each widget
that needs more talks to its own helper, a small Rust program that listens on `127.0.0.1` only. They are
built to stay out of a game's way, and most of them run at low priority.

## Install

You need Windows, iCUE 5.54 or newer and [Rust](https://rustup.rs). The MSVC toolchain works as it is. The GNU one also
needs `dlltool` from MSYS2 (`mingw-w64-x86_64-binutils`).

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
powershell -ExecutionPolicy Bypass -File scripts\install.ps1
```

The first script puts the programs and `.icuewidget` files in `dist\`. The second copies the programs to your user
folder, starts them and adds them to Startup. For only some of them, use `-Only`:

```powershell
powershell -ExecutionPolicy Bypass -Command "scripts\install.ps1 -Only app-dock,edge-touch-fix"
```

Then in iCUE, press **+** above the list of widgets, pick each `.icuewidget` file and allow the permissions it asks for.

### Audio Deck

Right-click the tray icon to connect Spotify or to start the helper with Windows. Connecting needs your own free app from
the [Spotify dashboard](https://developer.spotify.com/dashboard). The page that opens walks you through it.

### AI Chat

It uses the Claude Code and Antigravity command line tools with the logins already on your PC, so install and sign in to
at least one of them first.

- Import `%USERPROFILE%\icue-ai-chat\AIChat.icuewidget`. The installer makes it for your PC with a private pairing token
  inside, so don't share that file.
- `install.ps1 -Voice` adds voice input. It needs Python and downloads a Whisper model, which then runs on your PC.
- `install.ps1 -LinkAntigravity` lets it write into chats that are open in the Antigravity app.

### Discord Helper

1. Make an app at [discord.com/developers](https://discord.com/developers/applications). On its **OAuth2** page turn on
   **Public Client** and add `http://localhost` under **Redirects**.
2. Paste the app's **Application ID** when `install.ps1` asks for it.
3. Paste the pairing code it prints into the widget's settings in iCUE, then tap **Connect** and approve it in Discord.

If Discord refuses, add your own account under **App Testers** on the app's page. Your Discord sign-in is kept as plain
text in `%USERPROFILE%\.discord-helper`, so don't share that folder.

### Edge Touch Fix

Nothing to set up. `edge-touch-fix.exe --quit` stops it and `--log` writes a `debug.log` next to it.

## What goes online

Nothing is collected. Audio Deck asks [LRCLIB](https://lrclib.net) for lyrics and Spotify for your library. Weather & Clock
asks [Open-Meteo](https://open-meteo.com) for the forecast, and [GeoJS](https://www.geojs.io) for your rough location if you
leave the city blank. Discord Helper and AI Chat only use the services they are for.

## Where things are

| Path | What it holds |
| --- | --- |
| `widgets/` | The five widgets, in plain HTML, CSS and JavaScript |
| `helpers/` | The Rust helpers, and `common/` with the small web server three of them share |
| `edge-touch-fix/` | The focus and cursor fix, in Rust with no dependencies |
| `scripts/` | Build, pack and install |

Run the tests with `cargo test`, and the Discord helper's with:

```powershell
$env:HELPER_EXE = "$PWD\dist\discord-helper.exe"; node --test helpers\discord\tests-node\bridge.test.js
```

Not made or endorsed by Corsair, Discord, Spotify, Anthropic or Google.
