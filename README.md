<p align="center">
  <img src="data/dev.ggram.Ggram.svg" width="128" height="128" alt="Telegnome icon">
</p>

<h1 align="center">Telegnome</h1>

<p align="center">
  <b>A Telegram client for Linux that works like Telegram for macOS and looks like a GNOME app.</b>
</p>

<p align="center">
  <img src="docs/screenshots/chat-light.png" alt="The main window in the light theme: the chat list with folder tabs, and an open chat with a pinned message, a photo, reactions and a sticker">
</p>

Telegnome is built on **[ggram](https://github.com/vgovras/ggram) by
[vgovras](https://github.com/vgovras)**, who did the hard part: a native GTK 4 client with the
design, the structure and the smooth scrolling this one stands on. Telegnome has been adding to
it since December 2026, and it's a separate project: please report problems with Telegnome here,
not to ggram. The protocol, encryption and sync are the work of
[TDLib](https://github.com/tdlib/td), Telegram's own library.

> [!WARNING]
> **Telegnome is vibecoded.** The changes on top of ggram are written by Claude, directed and tried out by one person who isn't a programmer. Expect rough edges, and read the code before trusting it with anything important.

Telegnome is not an official Telegram app. The screenshots show made-up chats.

## The goal

What Telegram for macOS does, with its shortcuts and its habits, in an app made of GTK and
libadwaita: sharp on every monitor at its own scale, with the desktop's fonts, accent color and
dark style.

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/list-amoled.png" alt="A group chat in the AMOLED theme without bubbles: names and photos on the left, times on the right"></td>
    <td width="50%"><img src="docs/screenshots/emoji-panel.png" alt="The emoji, sticker and GIF panel docked beside a chat"></td>
  </tr>
  <tr>
    <td align="center">AMOLED theme, chats without bubbles</td>
    <td align="center">Emoji, stickers and GIFs beside the chat</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/quick-switcher.png" alt="The quick switcher with recent and popular chats"></td>
    <td width="50%"><img src="docs/screenshots/location.png" alt="A place from a message on a map"></td>
  </tr>
  <tr>
    <td align="center">Ctrl+K jumps to any chat</td>
    <td align="center">Locations</td>
  </tr>
</table>

## What works

- **Chats:** folders with an editor, archive, pinned chats in any order, muting for as long as you
  like, drafts, clearing the history, deleting or leaving with an Undo, search in one chat (by
  person and date) or everywhere, a quick switcher, chats in windows of their own, messages that
  delete themselves, Saved Messages sorted by chat and by tag, folder colors and tags, Telegram links from the browser
  (`tg://`)
- **Messages:** replies with quotes, editing, forwarding with or without the sender's name,
  reactions, animated effects, formatting as you type, polls, checklists, albums, comments, link previews, Instant View, rich text
  articles, spoilers, big emoji, bots with their buttons and commands, and bots used inside any
  chat, such as `@gif`
- **Who saw it:** who reacted to a message, who read it and when, and buttons that jump to unread
  mentions and new reactions
- **Selecting and dragging:** a click on a message's time selects it, single pictures of an album
  can be picked, and media can be dragged into another chat
- **Sending:** photos that can be cropped, drawn and written on, decorated with stickers and
  adjusted in light and color, videos that can be trimmed, cropped, compressed,
  silenced or sent as GIFs, dragged into any order, with the text above or below them, files, the
  camera, voice and round video messages that can be paused and trimmed, locations, contacts,
  scheduled and silent messages, reminders, suggestions while typing `:emoji` or `#hashtag`
- **Media:** a photo viewer, videos with playback speed, full screen and picture-in-picture, times
  in texts that start a video there, a player for songs and voice messages that listens to the
  media keys, animated stickers, custom emoji, saved GIFs, voice messages as text
- **Profiles:** profile photos and their history, shared media, groups in common, blocking and
  reporting, editing your own profile and the groups you manage
- **Groups and channels:** new groups and channels, member lists, admin rights and permissions,
  handing a group over, invite links, join requests, topics, communities, writing as one of your channels, the log of
  recent actions, statistics with graphs, boosts, similar channels
- **Translation:** single messages or whole chats, with a list of languages to leave alone
- **Stickers and emoji:** your sets in your order, an archive, trending sets, a quick reaction
- **Keyboard:** chats, messages, folders and accounts without the mouse, with the keys of Telegram
  for macOS, or with your own
- **Look and motion:** color themes, chat themes and wallpapers, also of your own colors and
  patterns, a dark theme at night, text size, chats with or without bubbles, reactions that burst,
  swipe gestures, GIFs that play in the chat
- **Account:** up to four accounts, privacy settings, active sessions, a passcode lock, a two-step
  verification password, proxies, data usage, and limits for the space that files take
- **Desktop:** light, dark and AMOLED themes, the system's accent color and fonts, notifications
  with sounds and exceptions, power saving, layouts from a phone's width up, English and Ukrainian,
  and every language pack of Telegram, custom ones by their link included (what only Telegnome
  has stays in English)

Some of this has only been tried with made-up chats so far, not on Telegram's servers.

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/player.png" alt="A group chat with songs and their covers, and the player above it"></td>
    <td width="50%"><img src="docs/screenshots/round-video.png" alt="Round video messages with what they reply to beside them"></td>
  </tr>
  <tr>
    <td align="center">Songs with covers, and a player</td>
    <td align="center">Round video messages</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/pick-pictures.png" alt="An album with one of its pictures picked"></td>
    <td width="50%"><img src="docs/screenshots/crop.png" alt="A photo of a lake being cropped to a square"></td>
  </tr>
  <tr>
    <td align="center">Picking single pictures of an album</td>
    <td align="center">Cropping, with fixed shapes</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/schedule.png" alt="A calendar and a time for sending a message later"></td>
    <td width="50%"><img src="docs/screenshots/instant-view.png" alt="An article opened in its own window"></td>
  </tr>
  <tr>
    <td align="center">Sending later</td>
    <td align="center">Instant View</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/settings.png" alt="Settings with themes, accent colors and wallpapers"></td>
    <td width="50%"><img src="docs/screenshots/phone.png" alt="The chat list, a chat and the settings in windows as narrow as a phone"></td>
  </tr>
  <tr>
    <td align="center">Themes and accent colors</td>
    <td align="center">Windows as narrow as a phone</td>
  </tr>
</table>

## What's planned

- A Flatpak package
- Later: secret chats, mini apps, calls

**Not planned:** stories, gifts and NFTs, live locations.

## Shortcuts

Cmd on macOS is Ctrl here. The most useful ones:

| Keys | What they do |
|---|---|
| Ctrl+K | Jump to a chat |
| Ctrl+Tab | Go through the chats you opened last |
| Alt+↑ / Alt+↓ | The chat above or below |
| ↑ / ↓ and Enter | Pick a chat while none is open |
| ← or Escape | One step back |
| Ctrl+F | Search in the open chat |
| Ctrl+Shift+F | Search everywhere |
| Ctrl+1 … 9 | Switch folders |
| Ctrl+0 | Saved Messages |
| Ctrl+O | Attach a file |
| Ctrl+Shift+arrows | Move a pinned chat, or a picture before sending it |
| Ctrl+R | Record a voice or round video message |
| Ctrl+, | Settings |
| Alt+1 … 4 | Switch accounts |
| Ctrl+L | Lock the app with your passcode |
| F9 | Hide or show the chat list |
| Ctrl+? | All shortcuts |

## Build it yourself

There are no downloads yet. Building needs Linux with a Wayland session, `make`, and Podman with
`podman compose`. Everything else stays inside a container.

1. Get your own `API_ID` and `API_HASH` from
   [my.telegram.org/apps](https://my.telegram.org/apps). Every Telegram client needs its own.
2. Copy `.env.example` to `.env` and fill both in. They are built into the app, so don't share
   the finished program.
3. Build and start it:

```sh
make build   # the container with all the tools
make run     # builds TDLib the first time, then Telegnome, and opens it
```

The first `make run` compiles TDLib from source. That takes a few minutes on a fast computer and
much longer on a slow one. It needs about 2 GB of memory for each file it compiles at a time, and
uses fewer at once when memory is short.

<details>
<summary>For developers</summary>

| Command | What it does |
|---|---|
| `make fast-check` | rustfmt check and clippy with `-D warnings` |
| `make fmt` | Format the code |
| `make shots` | Screenshots of made-up chats in `build/shots` |
| `make bench` | Layout time per frame while resizing, opening chats and switching folders |
| `make icons` | Draw the symbolic icons again from the design |
| `make pot` / `make po` | Update the translation template / compile the translations |
| `make shell` | A shell in the container |
| `make clean` | Remove containers and volumes, **including the login session** |

It's Rust with [relm4](https://relm4.org), GTK 4.24, libadwaita 1.10, GStreamer for sound and
video, ThorVG for animated stickers, libshumate for maps, and TDLib 1.8.73 through a copy of
[tdlib-rs](https://github.com/FedericoBruzzone/tdlib-rs) in `vendor/`.

One thread reads TDLib's updates, `App::route` hands each one to the feature that owns it, and
`Store` caches chats, users and folders. The code is in `src/app` (window and routing),
`src/features` (one folder per feature), `src/components` (shared widgets), `src/modules` (domain
logic) and `src/libs`. ggram's design system is in [`docs/design`](docs/design), and
[`AGENTS.md`](AGENTS.md) describes every part.

`make appimage` comes from ggram and hasn't been tried since Telegnome split off.

</details>

## License

[GNU GPL v3 or later](LICENSE), the same as ggram. Telegnome is a modified version of ggram;
[the commit history](https://github.com/DirtyDDDCheap/Telegnome/commits/main) shows every change
and its date.
