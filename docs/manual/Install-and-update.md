# Install and update

Version 0.2.0 is the first one for everybody. A package with `-rc` in its name is a candidate for it, and one with `-trial` was made to try something. On a Mac, see [Install on a Mac](Install-on-a-Mac.md).

Maps you save open in every later version. Only those saved with a trial from before 0.2.0 do not: the map file was a draft then.

## Windows

You need a 64-bit PC with Windows 10 or 11.

**With the installer (`.msi`)**

1. Open the file.
2. Windows may say "Windows protected your PC", because we have not paid for a certificate. If you trust where you got the file, press **More info**, then **Run anyway**.
3. Go through the installer. It asks for no administrator.
4. Choose FantasyMapCraft in the Start menu.

The installer has been tried by hand on Windows 11, not on Windows 10 yet.

**Without installing (`.zip`)**

1. Choose **Extract All** first. The program does not run from inside the ZIP.
2. In the new folder, open `fantasymapcraft.exe`. The same warning may come up.

<!-- picture: The extracted Windows portable folder, showing the app and command-line tool. -->

## Linux

You need a desktop with X11 or Wayland, a working graphics driver, and a system about as new as Ubuntu 22.04 or Debian 12.

**Ubuntu, Debian and their relatives (`.deb`)**

Open the file with your software installer. Or open a terminal in its folder and type this, with the file's own name:

```sh
sudo apt install ./NAME-OF-THE-FILE.deb
```

Then choose FantasyMapCraft in the menu of programs.

**Other systems (`.tar.gz`)**

Unpack it into a folder of its own and start `bin/fantasymapcraft` in it. If it does not start, run it in a terminal: it says what is missing. The `README.txt` in the folder lists what it needs.

There is no RPM and no Flatpak.

## Install a newer version

1. Save your map and close the program.
2. Copy your `.fmap` files to another folder, to be safe.
3. Install the new package. With a `.zip` or `.tar.gz`, unpack it into a new folder.
4. Open your map. If it was made with an older version, the first save asks what to do with the old file: see [older and newer versions](Saving-and-getting-work-back.md#older-and-newer-versions).

**Help → Update Software…** says whether there is a newer version. On Linux it can install it for you; on Windows and on a Mac it opens the page: see [Help and updates](Help-and-updates.md#update-software).

## Remove it

- Windows: **Settings → Apps**, or delete the folder you unpacked.
- Linux: your software installer, or `sudo apt remove fantasymapcraft`; or delete the folder you unpacked.

Your maps stay where they are.
