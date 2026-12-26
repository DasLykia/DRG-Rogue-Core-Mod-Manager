# Credits and sources

This build uses none of the original game's own files.

The save editor's enhancement tree, trophy wall, biome and boss pictures are loaded at run time from
the Deep Rock Galactic wiki (deeprockgalactic.wiki.gg); nothing of them is shipped with the app. The
enhancement tree's layout and texts are data read from the game's assets and written into
`src/enhancements.rs`.

The cosmetic-tree pictures (`assets/cosmetics1.png`, `assets/cosmetics2.png`) are cut from the
app owner's own in-game screenshots of the two cosmetic sheets, so the save editor shows each item
as the game does. Deep Rock Galactic: Rogue Core and its art belong to Ghost Ship Games.

The save editor contains only numbers and IDs read from Deep Rock Galactic: Rogue Core's data (class IDs, the XP table, the node lists of the enhancement tree and both cosmetic sheets; see MECHANICS.md). It reads and writes the player's own save with [uesave](https://github.com/trumank/uesave-rs) (MIT).

Wiki pages are shown with Microsoft Edge WebView2 through [wry](https://github.com/tauri-apps/wry) (MIT/Apache-2.0). `assets/WebView2Loader.dll` is Microsoft's redistributable WebView2 loader (from the WebView2 SDK, shipped in the `webview2-com-sys` crate); it must sit next to the program. Class portraits on the wiki page are loaded at run time from deeprockgalactic.wiki.gg.

## Files from the original used in this build

None. The app bundles no image, font, sound or code file from the original program or the game.

What was taken from the original Deadlock Mod Manager 2.3.0 (read from `deadlock-mod-manager.exe`, unpacked from the `Deadlock.Mod.Manager_2.3.0_x64-setup.exe` installer, embedded `assets/index-qfzktzOi.css` and `assets/index-DHbMZv7z.js`) is only *values*, re-implemented in Rust:

- theme colours (`--background`, `--card`, `--primary`, `--secondary`, `--muted`, `--border`, `--destructive`, `--toast-background`, `--sidebar-border`) and the 0.5 rem corner radius;
- layout of the main screen (sidebar groups, top launch bar, library cards with on/off switch, status bar), seen in the embedded `assets/preview-ngAZ7C1A.png`;
- the German menu wording from its own German translation ("Meine Mods", "Mods entdecken", "Mods hinzufügen", "Downloads", "Einstellungen").

The original's logo, name, Geist font and artwork are not used.

## App icon

`assets/icon.png`: the logo made for this app (cut to its round badge in code). `assets/app.ico` is made from it at build time.

## Data at run time

- Mod list, pictures, descriptions and files: Nexus Mods (https://www.nexusmods.com), public GraphQL API v2 and REST API v1. Pictures are cached in `%APPDATA%\CoreModManager\thumbs`.
- CJK text is drawn with fonts already installed in Windows (Microsoft YaHei, Yu Gothic, Malgun Gothic) when present; they are read from `C:\Windows\Fonts`, not copied.

## Libraries

eframe/egui (MIT/Apache-2.0), image, ureq, native-tls, serde, serde_json, zip, rfd.
