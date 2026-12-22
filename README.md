# RustTorrent
BitTorrent client written in Rust

> **Status:** This project is still under active development. Features, UI layout, and behavior may change frequently, and some bugs are still being addressed.

## Roadmap / Known Issues
- Improve the UI.
- Add a **Settings** menu.
- Display peers for the active/selected torrent.
- Register as the default client for `.torrent` files and handle `magnet:` links from browsers.
- Persist session state, resume data, and download history.
- Add download and upload speed limits.
- Add network/VPN interface binding to prevent IP leaks.
- Fix a bug where unselected files start downloading after the selected file finishes.
- Fix a bug where unselected files are created as 0-byte placeholders in the output directory.
- "downloads" folder is created automatically when the program is opened.

# Credits
BitTorrent engine provided by librqbit.

GUI framework provided by eframe and egui.

Async runtime, networking, dialogs, hashing, and encoding provided by tokio, reqwest, rfd, sha1, and urlencoding.

# Disclaimer
This is an unofficial, community project. It is not affiliated with, endorsed by, or sponsored by the authors of librqbit, egui, or the BitTorrent specification maintainers.
All trademarks are the property of their respective owners.
