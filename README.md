# Local Achievements

![Local Achievements](assets/banner.png)

Achievements, a 100% checklist and a map for **GTA VI on PC** (VODKA, LarpCity and other builds), kept on **your PC only**.
Two files in the `mods` folder: the mod, `local_achievements.dll` (about 30 MB, with the map), and the photo pack, `local_achievements.pak` (about 650 MB).

**Made by [Kindeeer](https://github.com/Kindeeer).** GPL-3.0-or-later. **[Download](../../releases/latest)** · **[Support on Ko-fi](https://ko-fi.com/kindeeer)**

[What's new](#whats-new-in-310) · [Install](#install) · [Photos on the map](#photos-on-the-map) · [Controls](#controls) · [Checklist](#the-100-checklist) · [Map](#the-map) · [Settings](#settings) · [Languages](#languages) · [Files](#files) · [Known limits](#known-limits) · [Support](#support)

- **Unlock notices** with the sound you choose (a chime, Xbox, PS4, PS5 or Steam style): a platinum one, and a count when several land at once.
- **The list on F7** (or the Xbox / PS button): unlocked and locked, progress bars, points, percent, dates, tabs and search.
- **A 100% checklist**: what the game counts towards 100%, and the extras it does not ("True 100%"), ticked from the running game by itself.
- **A map of Leonida** inside the mod: collectibles, places, animals and vehicles, with photos and where you are.
- **6 notice styles** that colour the list too, one of them your own.
- **Pads, keyboard and mouse**: the button prompts follow what you use.
- **13 languages.**
- **No account, no network, no keys.** Nothing goes to Xbox Live or anywhere else. Game save files are never opened or changed.

## What's new in 3.1.0

- **The photos are their own file**: the photos of places are in `local_achievements.pak`, beside the DLL. The DLL, with the map, is now about 30 MB, so an update that changes only the mod is small. The pack changes only when the photos do.
- **Without the pack** everything works (the achievements, the checklist, the map with its pins, guiding to a place and the descriptions); only the photos of places are missing, and the page's header says where to put the pack.
- **Screenshots**: the list stays on screen while a screenshot tool is in front (Win+Shift+S, the Snipping Tool, ShareX, Lightshot, Greenshot), so it is in the picture.

**Coming from 3.0.0:** replace `mods\local_achievements.dll` and put `local_achievements.pak` beside it.

## What's new in 3.0.0

- **The 100% checklist**, a new tab: story and tasks, exploration and activities, discovery, and the extras the game does not count. Each line opens into its single things.
- **Ticked by itself**: after you load a save, each time the game saves (about once a minute while you play) and when you ask. The mod only reads the running game's own data: it never writes to the game or to a save.
- **Mission names stay hidden** until the one before is done, so the list does not spoil the story. It can be turned off.
- **Things that can be missed** have a red **!**.
- **Sound styles**: the built-in chime, Xbox style (three sounds, by the achievement's points: under 20, 20 to 39, 40 and more), PS4 style, PS5 style (with its own sound for the last one), Steam style and Steam style 2. A style plays as you choose it.
- **A welcome window** on the first start: how to open the list, the notice style, the colour and the sound. It comes back from the settings (Tutorial).
- **Settings in groups**: Controls, Customization, Sound, General and Other.
- **The map**, a new tab: one list on the left, the map on the right, show all or hide all, photos of places, and an arrow where you stand.
- **The game pauses** while the page is open, with the game blurred behind it (a setting).
- **One folder**: everything the mod keeps is in `mods\Local-interactives\`: `local_achievements.txt` and the log `local_achievements.log`.
- **Bigger download**: the map and its photos (since 3.1.0 in their own pack). Nothing is fetched from the internet.

**Coming from 2.0.0:** replace `mods\local_achievements.dll`. On the first start your progress, settings and ticks are moved from `mods\local-achievements\` into `mods\Local-interactives\local_achievements.txt`; after that the old folder can be deleted. Your own icons, names, sounds and theme files are no longer used.

## Notice styles

![Notice styles](assets/gallery-5-notices.png)

| Style | What it looks like |
|---|---|
| **Original** | A card with the name, the points and a bar of how many you have. |
| **Xbox style** | A dark pill with a round badge. |
| **PlayStation style** | A compact banner with a bronze, silver or gold cup, by the points. |
| **Minimal** | Two lines of text beside a thin bar. |
| **Glass** | A tinted card with a progress ring. |
| **Custom** | Yours: the layout, 10 accent colours, 6 backgrounds, see-through or a glow. |

Each style also has its colours for the list:

![The list in each style](assets/gallery-6-looks.png)

The styles are the mod's own drawings: no logos or console artwork.

## Pictures

| | |
|---|---|
| ![The list](assets/gallery-1-list.png) | ![Pads](assets/gallery-2-pad.png) |
| ![Settings](assets/gallery-7-settings.png) | ![Custom style](assets/gallery-8-custom.png) |
| ![Search](assets/gallery-3-search.png) | ![On-screen keyboard](assets/gallery-4-keyboard.png) |
| ![The map](assets/gallery-10-map.png) | ![The checklist](assets/gallery-11-checklist.png) |

## Install

1. Close the game.
2. Download `local-achievements-<version>.zip` from [Releases](../../releases) and unzip it into your emulator's folder
   (where `vodka.exe` is), so that you have `mods\local_achievements.dll`.
3. Download `local_achievements.pak` from the same release and put it beside the DLL: `mods\local_achievements.pak`
   (or in `mods\Local-interactives\`). Without it the places have no photos; everything else works. See [Photos on the map](#photos-on-the-map).
4. Start the game, load a save and press **F7**.

**On Kelvaroq:** in the launcher, Mods → **Add a mod…** and choose `local_achievements.dll`; then **Open mods folder** and put
`local_achievements.pak` there too.

**Updating:** the pack changes only when the map or its photos do. Its SHA-256 is in each release's notes: if it is the same as
the one you have, download only the zip.

Play in **borderless window** mode: the overlay is a window over the game and may not show in exclusive fullscreen.

To turn it off, delete `mods\local_achievements.dll` (and `local_achievements.pak`).

## Photos on the map

The photos of places are in a separate file, the **photo pack** (`local_achievements.pak`, about 650 MB).
Without it everything works, the map too; only the places have no photos. To get them:

**VODKA and other builds with a `mods` folder**
1. Open the [latest release](../../releases/latest) and download **`local_achievements.pak`** (under *Assets*).
2. Put it in the same `mods` folder as `local_achievements.dll`:
   ```
   <emulator folder>\mods\local_achievements.dll
   <emulator folder>\mods\local_achievements.pak
   ```
   (`mods\Local-interactives\local_achievements.pak` works too.)
3. Start the game, open the **Map** tab and choose a place: its photo is there.

**Kelvaroq**
1. Download **`local_achievements.pak`** from the [latest release](../../releases/latest).
2. In the Kelvaroq launcher go to **Mods** and click **Open mods folder**.
3. Put `local_achievements.pak` in that folder, beside `local_achievements.dll`.
4. Start the game and open the **Map** tab.

**Still no photos?** The page's header shows *Photo pack not found*. Check that the file is named exactly `local_achievements.pak`
(Windows may hide the `.pak`), that it is in the folder named above, and that it comes from the same release as the DLL.
The log `mods\Local-interactives\local_achievements.log` says where the mod looked and why it did not use a pack.

## Controls

| | Keyboard and mouse | Xbox | PlayStation |
|---|---|---|---|
| Open or close the page | F7 | Xbox button | PS button |
| Choose | arrows, mouse | d-pad, stick | d-pad, stick |
| Tabs (list, checklist, map), and the gear after them | Tab | LB / RB | L1 / R1 |
| Scroll a page, or the next section | PgUp / PgDn | LT / RT | L2 / R2 |
| Search | type, or click | Y | Triangle |
| Settings | the gear | X | Square |
| Back | Esc | B | Circle |

On the map the sticks move and the triggers zoom; the prompts at the bottom of the page show every key and button.

Works with Xbox pads, DualSense and DualShock 4, over USB and Bluetooth. The key and the pad button that open the page can be changed.

## The 100% checklist

- **What counts**: the lines the game itself counts towards 100%, with how far each is.
- **True 100%**: the extras the game does not count, marked as such.
- **Where the ticks come from**: `auto` reads the running game whenever the page opens, `button` only when you ask, `manual` reads nothing and you tick by hand. Your own ticks are kept apart and a reading never removes them.
- A few things leave no trace in the game's data; those are ticked by hand.

## The map

- Collectibles, places, missions, shops and services, and where animals and vehicles are most often found.
- Photos of almost every place (over 5,300 of about 5,500), numbered places, the districts' names, and an arrow where you are.
- The unique weapon variants: where each one is and how to get it.
- Hints for places in all 13 languages.
- Choose a line in the checklist and the map shows where it is.
- Everything is inside the DLL: nothing is loaded from the internet.

## Settings

Open the page and choose the gear. The settings are in groups: Controls, Customization, Sound, General and Other.

- **Open with a key**: a key alone, or with Ctrl, Shift or Alt.
- **Open with the pad**: the Xbox / PS button, or 2-3 buttons held together. A Default button puts either back.
- **Where notices show**: the four corners, or the middle at the top or the bottom.
- **Notice style**, with a sample. On Custom, Y / Triangle or the Edit button opens its editor.
- **How long notices stay.**
- **Sound style** (it plays as you choose it) and **volume**, or no sound.
- **Language**: the game's, Windows', or one you pick.
- **Checklist**: read by itself, on a button, or by hand; hide mission names.
- **Pause the game** while the page is open.
- **Back up** your progress, and **restore** the last copy.

## Languages

![Languages](assets/gallery-9-languages.png)

Picked from the game's language, from Windows', or by you in the settings.

| Language | `language =` | Menus | Achievement names | Checklist and map names |
|---|---|:---:|:---:|:---:|
| English | `en` | ✅ | ✅ | ✅ |
| Polski (Polish) | `pl` | ✅ | ✅ | ✅ |
| Deutsch (German) | `de` | ✅ | ✅ | ✅ |
| Français (French) | `fr` | ✅ | ✅ | ✅ |
| Italiano (Italian) | `it` | ✅ | ✅ | ✅ |
| Español (Spanish) | `es` | ✅ | ✅ | ✅ |
| Português (Portuguese) | `pt` | ✅ | ✅ | ✅ |
| Русский (Russian) | `ru` | ✅ | ✅ | ✅ |
| 日本語 (Japanese) | `ja` | ✅ | ✅ | ✅ |
| 한국어 (Korean) | `ko` | ✅ | in English | ✅ |
| 简体中文 (Simplified Chinese) | `zh-hans` | ✅ | in English | ✅ |
| 繁體中文 (Traditional Chinese) | `zh-hant` | ✅ | in English | ✅ |
| Türkçe (Turkish) | `tr` | ✅ | in English | in English |

The short descriptions of missions are in English and Polish.

Something sounds wrong in your language? Open an issue.

## Files

| File | What |
|---|---|
| `mods\Local-interactives\local_achievements.txt` | Everything the mod keeps: your progress, settings, checklist ticks and copies of your progress, each in its own part (`[[achievements.ini]]`, ...). |
| `mods\Local-interactives\local_achievements.log` | What the mod did in the last run. Send it with a bug report. If the folder cannot be made, it is in `%TEMP%`. |

| `mods\local_achievements.pak` | The photos of places (or in `mods\Local-interactives\`). |

The map, its icons, the names and the sounds are inside the DLL.

<details>
<summary>Every setting (the <code>[[achievements.ini]]</code> part)</summary>

| Setting | Values |
|---|---|
| `language` | `auto` (the game's), `windows`, or a code from the table above |
| `key` | `F7`, or a combination such as `Ctrl+Shift+A` |
| `pad_button` | `on`, `off`, or buttons such as `LB+RB+Down` |
| `popup`, `sound` | `on`, `off` |
| `sound_style` | `chime`, `xbox`, `ps4`, `ps5`, `steam`, `steam2` |
| `popup_position` | `top-right`, `top-left`, `bottom-right`, `bottom-left`, `top`, `bottom` |
| `popup_theme` | `own`, `xbox`, `playstation`, `minimal`, `glass`, `custom` |
| `popup_seconds`, `volume` | seconds, and 10-100 |
| `accent` | a colour such as `#6BBF3A` |
| `custom_layout`, `custom_accent`, `custom_background`, `custom_effect`, `custom_list` | the Custom style, as its editor sets it |
| `list_scale`, `list_side`, `list_opacity` | 70-130, `middle` / `left` / `right`, 50-100 |
| `checklist` | `auto`, `button`, `manual` |
| `hide_missions` | `on`, `off` |
| `pause_game` | `on`, `off` |

</details>

## How it works

At start the mod looks in the game's code for the routine that sends the game's achievement reports (by its bytes, not a fixed address,
so it can work on other game versions), and reads the reports there before they go on. If it is not found, the mod does nothing and says so in its log.
If the emulator already has these achievements built in, the mod stands aside so nothing shows twice.

The checklist reads the running game's own counts (statistics, found collectibles, completed missions) after a save is loaded and as the game saves.
It only reads: nothing in the game or in its saves is changed.

**Performance:**
- The mod draws only while a notice or the list is on screen; the rest of the time it draws nothing.
- The checklist reads the progress on a thread of its own, so the game does not wait for it: about 10 seconds once after a save is
  loaded (7 to 15 s in our tests), then about 1 to 1.5 seconds each time the game saves (about once a minute).
- The map and the photo pack are not loaded into memory as a whole: only the parts of the map and the photos you look at are read from the disk.
- In our tests there was no fps drop you could notice.

## Known limits

- Tested on **VODKA 0.7.0 and 0.7.1, Kelvaroq and Jax, with GTA VI 1.0.2.1**. Earlier versions were also reported working on LarpCity, larp-amd, victory-bogdy, MiniXS and Gimmzy. On other builds the checklist may not read, and can be ticked by hand.
- The arrow on the map and the pause work only on GTA VI 1.0.2.1; on other versions they are left out.
- Not yet seen working: billiards, golf and medals lines, and a race actually won. After a second save is loaded in one session, vehicles, weapons and animals show after the game's next save.
- The photo pack is large (about 650 MB); it can be left out, and the map works without it.
- Some antivirus programs may flag the DLL: it reads the game's memory and the keyboard while the game runs. The SHA-256 of each release is in its notes.
- If the Xbox button opens the Xbox Game Bar as well, turn that off in Windows: Settings → Gaming → Game Bar → "Open Game Bar using this button on a controller".
- Exclusive fullscreen may hide the overlay.
- **Spoilers:** in the game, mission names stay hidden until you get there. The checklist's data files in this repository (`crates/larp-achievements/src/checklist`, `.../map`) name every mission in order.

## Support

The mod is free. If you enjoy it, you can buy me a coffee on [Ko-fi](https://ko-fi.com/kindeeer) ❤️

## Build

Windows, Rust (the version in `rust-toolchain.toml`) and the MSVC build tools:

```
cargo build --release -p local-achievements
```

The DLL is `target\release\local_achievements.dll`. GitHub Actions builds it on every push.

## Credits

- **Kindeeer**: this mod, the achievements code (also proposed to VODKA as [skuza-oss/vodka#501](https://github.com/skuza-oss/vodka/pull/501)), the checklist and the map.
- [VODKA](https://github.com/skuza-oss/vodka) by skuza (GPL-3.0-or-later): `crates/larp-formats` (its `gfx` part) and `crates/larp-opus` are taken from it unchanged.
- LarpCity [#3313](https://git.larpcity.xyz/larpcity/larp/pulls/3313) by **zorde23**: reading the progress from the game's report.
- LarpCity [#4686](https://git.larpcity.xyz/larpcity/larp/pulls/4686) by **Lucy (Amzi-01)**: the notice, list and chime design.
- [libopus](https://opus-codec.org) by Xiph.Org and others (BSD-3-Clause, `third-party/opus-1.5.2/COPYING`).
- [gta6-hash-database](https://github.com/NotHGM/gta6-hash-database) by **NotHGM** (MIT): the numbers of the game's own labels for the standout vehicles and the weapons' unique variants.

Not affiliated with Rockstar Games, Take-Two, Microsoft or Sony. Grand Theft Auto VI, its names, pictures and map belong to Rockstar Games / Take-Two Interactive.

## Licence

GPL-3.0-or-later, see [LICENSE](LICENSE). Copyright (C) 2026 Kindeeer.
