<p align="center"><img src="data/icons/hicolor/scalable/apps/io.github.riyaniii.Conversations.svg">
<h1 align="center">Conversations</h1>
<p align="center">Chat on WhatsApp.</p>

Conversations is an unofficial WhatsApp client for GNOME, with a libadwaita UI. It links to your phone like WhatsApp Web, and keeps your chats in an encrypted archive on your computer.

## Features

- A libadwaita UI that works on desktops, tablets and phones
- Link with a QR code or a pairing code
- Replies, reactions, edits and deleting messages
- Photos, videos, voice messages and files
- Groups, pinned, archived and muted chats
- Search through all of your messages
- Notifications, even while the window is closed

It talks to WhatsApp through its own engine in `src/integrations/whatsapp`, built on [whatsapp-rust](https://github.com/oxidezap/whatsapp-rust).

Conversations is not made by or affiliated with WhatsApp or Meta.

<p align="start">
  <a href="https://www.buymeacoffee.com/riyanparvez">
    <img src="assets/badges/bmc.svg" height="70">
  </a>
</p>

### Installation
You can install Conversations as a flatpak on Linux
<table>
  <tr>
  <td>
    <p>
      <a href="https://github.com/riyaniii/Conversations/releases">
        <img src="assets/badges/github-stable.svg" height="120">
      </a>
    </p>
  </td>
  </tr>
</table>

Download `io.github.riyaniii.Conversations.flatpak` from the [latest release](https://github.com/riyaniii/Conversations/releases/latest) and install it with `flatpak install --user io.github.riyaniii.Conversations.flatpak`.


<table>
  <tr>
    <td align="center">
      <img src="assets/Screenshots/chat.png" width="100%">
      <br>
      <strong>Chat</strong>
    </td>
    <td align="center">
      <img src="assets/Screenshots/status.png" width="100%">
      <br>
      <strong>Status</strong>
    </td>
  </tr>
  <tr>
    <td align="center">
      <img src="assets/Screenshots/calls.png" width="100%">
      <br>
      <strong>Calls</strong>
    </td>
    <td align="center">
      <img src="assets/Screenshots/communities.png" width="100%">
      <br>
      <strong>Communities</strong>
    </td>
  </tr>
</table>

### Building

Build it with GNOME Builder, or with `flatpak-builder`:

```sh
flatpak install flathub org.gnome.Sdk//51 org.freedesktop.Sdk.Extension.rust-stable//26.08 org.freedesktop.Sdk.Extension.llvm22//26.08
flatpak-builder --user --install --force-clean _flatpak io.github.riyaniii.Conversations.json
```

The engine plays and records call audio through PipeWire, whose bindings need libclang from the LLVM extension.

### Credits

- PDF previews are rendered with [Poppler](https://poppler.freedesktop.org/)'s `pdftoppm` (GPL-2.0-or-later).
- Map previews use tiles from [OpenStreetMap](https://www.openstreetmap.org/copyright), © OpenStreetMap contributors.

### License

Conversations is licensed under the GPL-3.0-or-later. Third-party notices are in `src/integrations/whatsapp/THIRD-PARTY-NOTICES.md`.
