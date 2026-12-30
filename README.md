<p align="center"><img src="docs/banner.svg" alt="Red ASCII Edge: touch widgets for the Corsair Xeneon Edge" width="100%"></p>

<p align="center">
<b>Nine touch widgets for the Corsair Xeneon Edge, drawn in red and black ASCII.</b><br>
Small Rust helpers do the work on your PC, and a separate fix stops the touch screen from pulling you out of your game.
</p>

<p align="center">
<a href="#-widgets">Widgets</a> · <a href="#-install">Install</a> · <a href="#-setup">Setup</a> · <a href="#-how-it-works">How it works</a> · <a href="#-what-goes-online">What goes online</a>
</p>

![Lyrics burning away in Audio Deck as the song plays](docs/audio-deck-lyrics.gif)

## ▓▒░ Widgets

| | Widget | What it does | Needs |
| --- | --- | --- | --- |
| `01` | [**Audio Deck**](#audio-deck) | Player, a volume slider for every app, Spotify library and lyrics | `AudioDeckHelper.exe` |
| `02` | [**Game Deck**](#game-deck) | Your games as cartridges, with controls for the one that is running | `game-deck-helper.exe` |
| `03` | [**App Dock**](#app-dock) | Switch, launch and snap windows, search apps, sleep or shut down | `app-dock-helper.exe` |
| `04` | [**Art Mode**](#art-mode) | Brush dial and shortcut keys for Clip Studio Paint and Moko Paint | `app-dock-helper.exe` |
| `05` | [**Wootility 80HE**](#wootility-80he) | Profiles, actuation and lighting for the Wooting 80HE | `app-dock-helper.exe` |
| `06` | [**AI Chat**](#ai-chat) | Talk to Claude and Antigravity, and follow chats open on your PC | `ai-chat-helper.exe` |
| `07` | [**Mail Brief**](#mail-brief) | The mail that needs you, from all your Gmail accounts | `mail-brief-helper.exe` |
| `08` | [**Discord Helper**](#discord-helper) | See who is talking, mute, deafen, switch channels, read pings | `discord-helper.exe` |
| `09` | [**Weather & Clock**](#weather--clock) | ASCII clock, live weather and world time zones | nothing |

Plus [**Edge Touch Fix**](#edge-touch-fix), which puts your cursor and focus back after you touch the Edge.

All screenshots use made-up data.

### Audio Deck

![Audio Deck with album art, a visualizer and the volume mixer](docs/audio-deck.png)
![Audio Deck searching Spotify, with covers next to the results](docs/audio-deck-library.png)

- A slider and mute button for every app that makes sound, and an output switcher
- Your Spotify library and search, with covers in red ASCII and a button to queue songs
- Timed lyrics in nine styles, including burn, karaoke, terminal and matrix
- Six visualizers, and album art redrawn in ASCII

### Game Deck

![Game Deck showing a running game and a shelf of game covers](docs/game-deck.png)

- Launch installed Steam games, sorted by recent, hours, name or favorites
- Finds VALORANT, League of Legends, Minecraft, Roblox and Epic games too. Add any other game to
  `%USERPROFILE%\icue-game-deck\data\custom_games.json`
- A session clock while you play, with buttons to focus, minimize or close the game
- Cover art in red ASCII, red mono or its original colors
- **RAND** picks something when you can't

### App Dock

![App Dock with open windows as cards and recent apps on the side](docs/app-dock.png)
![The App Dock power menu with sleep, lock, shut down and restart](docs/app-dock-power.png)

- Tap a card to switch to a window, minimize it or close it
- **SNAP** places windows side by side, on any monitor
- **Win + Alt + Space** opens a search bar for apps and websites on the screen you are using. Change the shortcut in the widget's settings
- **POWER** sleeps, locks, restarts or shuts down. Windows still asks about unsaved work

### Art Mode

![Art Mode with a brush size dial and twelve tool keys](docs/art-mode.png)

- Turn the dial for brush size, zoom or opacity
- Hold keys for pan, color pick, straight line and move
- Follows whichever of the two apps is in front
- **KEYS** lets you change any shortcut on the widget itself

### Wootility 80HE

![Wootility 80HE with four profiles, a lit keyboard and actuation controls](docs/wootility.png)

- Switch between the profiles stored on the keyboard
- Change actuation, Rapid Trigger and Tachyon mode, or tap a preset
- Paint single keys or whole zones
- Talks to the keyboard over USB, so Wootility doesn't have to be open

### AI Chat

![AI Chat following a Claude task with a live checklist](docs/ai-chat.png)

- Ask Claude, Antigravity or both, by text or voice
- See which chats are working right now, follow their checklists and answer them
- Send files, screenshots and pasted images
- Read your regular chats from the Claude app

### Mail Brief

![Mail Brief with five mails that need an answer, soonest deadline first](docs/mail-brief.png)

- Gemini reads your new mail at 8:00 and 20:00 and sorts out what needs you
- Deadlines come first, and possible scams are marked
- Ticking something off never changes your mailbox

### Discord Helper

![Discord Helper with a voice channel and recent pings](docs/discord-helper.png)

### Weather & Clock

![Weather & Clock with an ASCII clock and an hourly forecast](docs/weather-clock.png)

### Edge Touch Fix

Touching the Edge normally moves your cursor there and takes focus away from the game on your main screen. This small
program puts both back straight away. It works on its own, without any of the widgets.

<img src="docs/line.svg" alt="" width="100%">

## ▓▒░ Install

You need Windows, iCUE 5.54 or newer and [Rust](https://rustup.rs). The MSVC toolchain works as it is. The GNU one also
needs `dlltool` from MSYS2 (`mingw-w64-x86_64-binutils`).

**1. Build** the programs and widgets into `dist\`:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
```

**2. Install.** This copies the programs to your user folder, starts them and adds them to Startup:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\install.ps1
```

For only some of them, use `-Only` with `audio-deck`, `game-deck`, `app-dock`, `ai-chat`, `mail-brief`, `discord` or
`edge-touch-fix`:

```powershell
powershell -ExecutionPolicy Bypass -Command "scripts\install.ps1 -Only app-dock,edge-touch-fix"
```

**3. Import.** In iCUE, press **+** above the list of widgets, pick each `.icuewidget` file and allow the permissions it
asks for.

| Widget | Where its file is |
| --- | --- |
| App Dock | `%USERPROFILE%\icue-app-dock\AppDock.icuewidget` |
| AI Chat | `%USERPROFILE%\icue-ai-chat\AIChat.icuewidget` |
| Mail Brief | `%USERPROFILE%\icue-mail-brief\MailBrief.icuewidget` |
| All others | `dist\` |

> [!WARNING]
> The files in your user folder hold a private key made for your PC. Don't share them.

## ▓▒░ Setup

Game Deck, App Dock, Weather & Clock and Edge Touch Fix need nothing more. Art Mode and Wootility 80HE only need App
Dock's helper running.

<details>
<summary><b>Audio Deck</b>: connect Spotify</summary>

Right-click the tray icon to connect Spotify or to start the helper with Windows. Connecting needs your own free app from
the [Spotify dashboard](https://developer.spotify.com/dashboard). The page that opens walks you through it.

</details>

<details>
<summary><b>AI Chat</b>: sign in, voice and Antigravity</summary>

It uses the Claude Code and Antigravity command line tools with the logins already on your PC, so install and sign in to
at least one of them first.

- `install.ps1 -Voice` adds voice input. It needs Python and downloads a Whisper model, which then runs on your PC.
- `install.ps1 -LinkAntigravity` lets it write into chats that are open in the Antigravity app.
- Your 20 newest regular chats from the Claude app are in the list too, with a violet speech bubble. They can only be
  read. Their messages come from what the app has saved on your PC, which is often just a summary. **Open in Claude**
  shows the chat in the app, and **Reply in a copy** goes on with it in the widget.

</details>

<details>
<summary><b>Mail Brief</b>: turn on the automation</summary>

1. In Antigravity, sign in to the **Gmail** plugin with each account. Read-only access is enough.
2. Open **Automations** and turn on **Mail Brief**. The installer adds it switched off. Change its schedule or
   instructions there.
3. Import the widget. Later runs of the installer update it in iCUE by themselves. Swipe to another page and back to see
   the change.

If Antigravity is on the **Turbo** preset, set the `mail-brief` project to **Request Review** under Settings > Projects.
Turbo allows every command, so the automation's own read-only limit may not hold.

Antigravity has to be running for the checks to happen. The widget says so when the last one is too old.

</details>

<details>
<summary><b>Discord Helper</b>: make a Discord app</summary>

1. Make an app at [discord.com/developers](https://discord.com/developers/applications). On its **OAuth2** page turn on
   **Public Client** and add `http://localhost` under **Redirects**.
2. Paste the app's **Application ID** when `install.ps1` asks for it.
3. Paste the pairing code it prints into the widget's settings in iCUE, then tap **Connect** and approve it in Discord.

If Discord refuses, add your own account under **App Testers** on the app's page. Your Discord sign-in is kept as plain
text in `%USERPROFILE%\.discord-helper`, so don't share that folder.

</details>

<details>
<summary><b>Edge Touch Fix</b>: options</summary>

`edge-touch-fix.exe --quit` stops it, and `--log` writes a `debug.log` next to it.

</details>

## ▓▒░ How it works

iCUE widgets are web pages, so on their own they can't change an app's volume or bring a window to the front. Each widget
that needs more talks to a small Rust program that listens on `127.0.0.1` only. The helpers refuse requests from websites
open in your browser: they check where a request comes from, or ask for a private key.

```text
  XENEON EDGE                        YOUR PC
 +------------------+               +---------------------+
 |  Audio Deck      | <-----------> |  AudioDeckHelper    | ---> volume, media, Spotify
 |  Game Deck       | <-----------> |  game-deck-helper   | ---> Steam and other games
 |  App Dock        | <--+          |                     |
 |  Art Mode        | <--+--------> |  app-dock-helper    | ---> windows, shortcuts, USB
 |  Wootility 80HE  | <--+          |                     |
 |  AI Chat         | <-----------> |  ai-chat-helper     | ---> Claude, Antigravity
 |  Mail Brief      | <-----------> |  mail-brief-helper  | <--- Antigravity automation
 |  Discord Helper  | <-----------> |  discord-helper     | ---> Discord
 |  Weather & Clock |               +---------------------+
 +------------------+
```

The helpers are built to stay out of a game's way, and several of them run at low priority.

## ▓▒░ What goes online

Nothing is collected.

| Widget | What it contacts |
| --- | --- |
| Audio Deck | [LRCLIB](https://lrclib.net) for lyrics, Spotify for your library and covers |
| Weather & Clock | [Open-Meteo](https://open-meteo.com) for the forecast, [GeoJS](https://www.geojs.io) for your rough location if you leave the city blank |
| AI Chat, Discord Helper | Only the services they are for |
| Mail Brief | Its automation gives your recent mail to Gemini through Antigravity, which keeps each run in its history. The brief is a plain text file in `%USERPROFILE%\icue-mail-brief` |
| Game Deck, App Dock, Art Mode, Wootility 80HE | Nothing. Game Deck reads the files that Steam and the other launchers keep on your PC |

## ▓▒░ Where things are

| Path | What it holds |
| --- | --- |
| `widgets/` | The nine widgets, in plain HTML, CSS and JavaScript |
| `helpers/` | The Rust helpers, and `common/` with the small web server four of them share |
| `edge-touch-fix/` | The focus and cursor fix, in Rust with no dependencies |
| `scripts/` | Build, pack and install |

`cargo test` runs the tests. With the GNU toolchain, use the linker settings from `scripts\build.ps1`. For the Discord
helper's own tests:

```powershell
$env:HELPER_EXE = "$PWD\dist\discord-helper.exe"; node --test helpers\discord\tests-node\bridge.test.js
```

<img src="docs/line.svg" alt="" width="100%">

<p align="center"><sub>Not made or endorsed by Corsair, Wooting, Valve, Celsys, Discord, Spotify, Anthropic or Google.</sub></p>
