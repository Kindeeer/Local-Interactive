# Local-Interactive and other mods

Which mods you can use together with Local-Interactive, and what to do when two of them get in each other's way.

For **Local-Interactive 7.0.0** and game version 1.0.2.1. Last checked: 31 December 2026.

> **We have not tried any of these pairs in the game ourselves yet.** The list comes from reading the public code of the other mods and comparing it with ours. When we have tried a mod in the game, its row will say so.

[Quick fixes](#quick-fixes) · [Works after a small change](#-works-after-a-small-change) · [Should work](#-should-work) · [Not known](#-not-known) · [Report a problem](#a-mod-is-missing-or-does-not-work)

## Update to 7.0.0 first

7.0.0 is made to get along better with other mods than 6.0.0:

- With **VISE**, the game itself can draw our icons on its map again.
- With **Direct Action Keyboard & Mouse**, the game should stay still while our menu is open.
- If another mod reads your achievements first, ours should still get them.

These changes have not been tried with the other mods in the game yet.

**Mandy:** version 2.2.6 of its launcher installs our very old version 1.0.0. Download the current one from our [releases](../../releases/latest) instead.

## Quick fixes

### Two mods open with F7

Changing the key in one of the two mods is enough.

**Local-Interactive:**

1. Start the game, load a save and press **F7**. If the other mod's window opens as well, close that one first.
2. Choose the **gear**, then **Keybinds**.
3. Choose **Keyboard and mouse**, then **Everywhere**.
4. Choose **Open with a key** and press the new key. A letter or a digit needs Ctrl, Shift or Alt with it, for example **Ctrl+Shift+A**.

If you can't get into the settings:

1. Close the game.
2. Open `mods\Local-interactives\local_achievements.txt` in Notepad.
3. Under `[[achievements.ini]]`, find the line that starts with `key =` and change it, for example to `key = Ctrl+Shift+A`. If there is no such line, add it there.
4. Save the file and start the game.

The Xbox / PS button on the pad keeps working either way.

**VISE** (its Mods page): open `vise.ini`, add `mods_key = F9` under `[luau]` and restart the game. On a pad the page opens with RB + D-pad Down.

**Menyoo DX12:** open `menyooStuff\menyooConfig.ini`, change `open_key` under `[settings]`, for example to `open_key = Insert`, and restart the game. You can also change it in Menyoo, under Settings.

**Mandy** (the port): F7 is its first-person view. While our mod uses F7, the view should not react to it. In Mandy, press **F1** and choose **Keys**, then **Function keys**, to give the view another key. **Shift+F7** should switch the view, too.

**Don't want to change anything?** Local-Interactive leaves F7 alone while you hold Shift, Ctrl or Alt. So **Shift+F7** should open only the VISE page. Our settings remind you of this. We do not know if Menyoo accepts Shift+F7.

### Our icons are missing on the game's map

1. Close the game.
2. Open `mods\Local-interactives\local_achievements.txt` in Notepad.
3. Under `[[achievements.ini]]`, set `places_drawn_by = mod`. If there is no such line, add it there.
4. Save the file and start the game. The mod now draws the icons itself.

### Achievements show twice

Open the settings (the gear) and turn off **The mod's achievements**. The checklist and the map stay, and your progress is kept.

### Two sets of arrows on the road

Open the **Better GPS** tab, right after the map, and turn off **Arrows on the road**. They are off until you turn them on.

## 🔧 Works after a small change

| Mod | Version | What happens | What to do |
|---|---|---|---|
| **VISE** | 1.2.5 | Its Mods page opens with F7, like our menu. | [Change one of the keys](#two-mods-open-with-f7), or open its page with Shift+F7 |
| **Menyoo DX12** | 4.3.2 | Opens with F7, like our menu | [Change one of the keys](#two-mods-open-with-f7) |
| **WorldSmith Trainer** | December 2026 | A player told us that its menu can open small, on the minimap or in our window | Close our window before you press F8. If it still opens on the minimap, turn off **Places on the minimap** in our settings |
| **GTA6Wheel** | December 2026 | A short press of Share on the wheel sends F7, which VODKA uses for first person. It can open our menu, too | [Change our key](#two-mods-open-with-f7) |
| **RAGE9 Achievement Notifier** | 1.4.0 | Both mods can show the same achievement | [Turn ours off](#achievements-show-twice) |
| **x3GPS** | 0.5.0 | Both mods can put arrows on the road | [Use one set of arrows](#two-sets-of-arrows-on-the-road) |
| **Photo Mode Extended** | 0.9.4 | On Suspect Native, versions up to 0.9.3 stop the game from starting, also without our mod | Use 0.9.4 or newer |

**Using a mod that needs VISE**, such as Modmee Character Editor, CineCam or Custom Radio? Then the VISE row is for you, too.

## ✅ Should work

We found nothing in the code of these that gets in our way.

| Mod | Version | Good to know |
|---|---|---|
| **Kerosene** | 0.15.6-alpha | |
| **GTA VI Trainer** (dliedke) | 2026-12-30.5 | |
| **ViceHook** | December 2026 | |
| **TrueKeys** | 0.6.3 | |
| **Direct Action Keyboard & Mouse** (larp-kbm-mod) | 1.3.0 | Needs Local-Interactive 7.0.0. With 6.0.0 on Tequila Native, the game may react to your keys while our menu is open |
| **Modmee Character Editor** | 0.43.8 | Needs VISE, see above |
| **CineCam** | 3 | Needs VISE, see above |
| **Custom Radio** | 2.1.0 | Needs VISE, see above |
| **DriveHUD** | 3.0.0 | Has its own GPS display. If it covers ours, move ours with **Arrange on screen** in the settings |
| **JaviMap** | December 2026 | Also a map with a checklist. Both can set the destination in the game, so use one of them for that |
| **Leonida Map** | 3.1.1 | Also a map with its own markers, so places can show twice |
| **Side Mission Markers** | 1.0.0 | Has its own markers, so places can show twice |
| **VI-Ultrawide** | 0.1.11 | Changes the size of the game's map. If our icons sit in the wrong place, please [tell us](../../issues) |
| **VIper** | 0.3.14-beta.1 | |
| **ViceX** | 2.2.2 | |
| **Riptide** | 1.26.3 | |
| **M0 Mod Menu** | 3.1.0 | |
| **ViceCam** | 1.2.2 | |
| **Persistent Cars** | December 2026 | |
| **Protagonist Swap** | 3.1.1 | |
| **Spotify Radio** | December 2026 | |
| **LeonidaSub** | 1.2.3 | |
| **gVIro Aim** | 0.5.0 | |
| **GTA 6 Speedometer** | 0.6.0 | |
| **Leonida Tools** | December 2026 | |
| **Vehicle Forge** | December 2026 | |
| **Controller Icons** | December 2026 | |
| **Palmline** | 0.2.1 | |
| **Keystone** | 0.3.0 | |
| **ViceLauncher** | December 2026 | A launcher. Our mod is on its list |

"December 2026" means the code as it was in that month, where we could not tie it to one version.

## ❓ Not known

| Mod | Why |
|---|---|
| **UltraFix** | We could not tell enough from its code |
| **4PlayersCoop** | Changes the port itself and uses several pads at once |
| **SixM, VI-MP** | Multiplayer. Local-Interactive is made for story mode |
| **Any mod that is not on this page** | Not checked. It may work well |

## A mod is missing or does not work?

Open an [issue](../../issues) and write:

- the name and version of the other mod,
- your port and its version,
- what happens, and whether it stops when you take the other mod out,
- the file `mods\Local-interactives\local-interactive.log`.

## How we checked

We compared the public code of each mod with the places in the game that Local-Interactive uses. Most of that was done with 6.0.0. For 7.0.0 we looked again only at what changed for other mods. This way we can miss things, and mods change often, so a row is only about the version in it.
