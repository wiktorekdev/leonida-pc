<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/img/leonida-dark.svg">
    <img alt="Leonida PC" src="docs/img/leonida-light.svg" width="310">
  </picture>
</h1>

AlexZero's Leonida Menu v0.7.1 for GTA VI story mode on [VODKA](https://vodka.build) and LarpCity.

<img src="docs/img/vehicle-spawner.jpg" alt="Vehicle spawner" width="100%">

## Install

1. Download Leonida Menu v0.7.1 from the [GoodFeelings Discord](https://discord.gg/xFGK9vnve6) and unzip `LeonidaLoader_v0.7.1.elf`.
2. Download `leonida.dll` from [Releases](https://github.com/wiktorekdev/leonida-pc/releases).
3. Put both files into the `mods` folder next to `vodka.exe` or `larp.exe`.

Updating from v0.6: delete `leonida-v06.dll` from `mods`. Your settings and saved vehicles are copied at the first start.

The port does not depend on the version of the emulator. It needs GTA VI 1.0.2.1 (Xbox build), and tells you if your game is another one.

## Controls

Press **F4** to open or close the menu on keyboard. The default controller shortcut is **R3 + D-pad Right**. Changing the pad combo in Settings leaves F4 unchanged.

| Pad | Keyboard |
|---|---|
| D-pad | Arrows |
| A / B | Enter / Backspace |
| LB / RB | PgUp / PgDn |
| LT / RT | Home / End |
| X / Y | Insert / Delete |
| L3 | F2 |

Where the menu asks for a text, type it, or pick the keys with the pad.

Find notifications under **Misc Menu > VI-Patches Menu > Notification Menu**.

## Left out

These parts of the PS5 menu are hidden:

- Radio, Leonida Player, TV channels, AirPlay, engine sounds, web browser
- VI2GETHER (online) and Lua plugins
- Own pictures in the menu's header and footer
- Temperatures and fan speed in the overlay
- Patches made for the console's own game code

Crash? Send `mods/leonida/leonida.log` in an [issue](https://github.com/wiktorekdev/leonida-pc/issues).

Tested on GTA VI 1.0.2.1 with VODKA 0.9.1 on Linux.

## Credits

Leonida Menu by AlexZero. PC port by wiktorekdev. Part of the v0.7 address map comes from [imintheclub's v0.7 port](https://github.com/imintheclub/leonidaloader-vodka-port). [Building](BUILD.md)
