# Leonida PC

An experimental compatibility port of Leonida Menu v0.6 for GTA VI Xbox **1.0.2.1** running in **LarpCity v1.3.1**. Use it in story mode with a backup of your saves.

[Download the preview](https://github.com/wiktorekdev/leonida-pc/releases/tag/v0.6.0-preview.1) · [Instrukcja po polsku](README.pl.md) · [Build and test](BUILD.md)

## Compatibility

| Official LarpCity package | Installer | In-game test |
| --- | --- | --- |
| Linux/Proton x64 | Passed | Tested on NVIDIA, Series S profile |
| Windows x64, NVIDIA / AMD / Intel Arc | Passed under Wine | Pending on native Windows |

The [stock DLL loader](https://github.com/larpcity/larp/blob/v1.3.1/apps/larp/src/mods.rs) loads the mod. Keep your existing launcher and graphics settings. The installer checks the [official v1.3.1 host hashes](https://github.com/larpcity/larp/releases/tag/v1.3.1) and the original menu file. **Check the game version yourself** before launching. The port depends on specific game addresses and a different title build can crash.

## Quick install

1. Close LarpCity. Download the ZIP for your operating system under **Assets** in the preview release. Windows users with any of the three GPUs use the same Windows ZIP.
2. Extract the installer directly into the LarpCity folder containing `bin/larp.exe`. Put your own unmodified `LeonidaLoader_v0.6.elf` beside the installer. This is the original Leonida mod file. You do not need a PS5 game dump.
3. On Windows double-click `Install-Leonida.exe`. On Linux open a terminal in the same folder and run the commands below.

```sh
chmod +x Install-Leonida
./Install-Leonida
```

4. Start LarpCity as usual. Once story mode loads, press **F4** or **R3 + D-pad Right**. Navigate with the arrows, Enter and Backspace.

The installer works offline. It reads the ELF as data, extracts five files locally and installs the compatibility DLL, patch and manifest. You can move the installer and ELF out of the game folder afterwards. Neither Python nor a compiler is required to install.

Expected loader SHA-256

```text
c4024da2a8e6e1958fb61c83de31e1427ddce7d9740f81f20db515cd6a8dccf0
```

## Verification and removal

- Run the installer again with `-check` and the same ELF to compare all eight files. It also accepts `-larp "path to Larp"` and `-loader "path to ELF"`.
- If a different copy exists, close LarpCity and move both `mods/leonida-v06.dll` and `mods/leonida-v06/` outside the LarpCity directory. Preserve the `data/` subfolder for your settings. This also uninstalls the mod.
- If the menu does not open, check `mods/leonida-v06.log` and ensure `LARP_NO_MODS=1` is unset. Look for an older Leonida DLL in other mod folders. Use F4 to avoid camera key conflicts.
- To report a problem, include the build, OS, GPU, steps and the relevant lines of the log. Remove personal paths. Keep game files, saves, dumps and the original loader out of reports.

## Preview status

The Linux smoke test covered setting and clearing three wanted stars, changing to a dog, an alligator and a pedestrian, creating an object and NPC, playing a clip, and spawning and entering an Emerus. HUD blur and 74 icons loaded. The alligator camera can clip through the ground. Custom radio is disabled and some notifications are unverified.

The mapping audit found 490 native handlers. The final session observed 69 returning at least once. A return does not prove a correct gameplay result. Another 69 internal game functions still lack implementations. Untested features may crash.

## Credits and scope

Unofficial community project. Leonida Menu is by AlexZero. The port draws on Kyty's menu loader work, the GTAVI native database and Revenge's build-specific native metadata. This repository contains the compatibility code, instruction offsets, selected mappings and tests. The releases omit the original Leonida loader, its menu and data files, the game, LarpCity and saves. No rights to third-party material are granted here.
