# Install on a Mac

For a Mac with Apple silicon (M1 or later) and macOS 11 or later. There is no version for Macs with an Intel processor.

Nobody has tried these steps on a Mac so far. If something is different on yours, please tell us.
A trial has `-trial` in its name.

## Put it in Applications

1. Open the `.dmg`.
2. Drag **FantasyMapCraft** onto **Applications** beside it.
3. Eject the disk image in Finder's sidebar. Open **Applications**, then double-click **FantasyMapCraft**.

If you have the `.zip`, double-click it to unpack it, then drag **FantasyMapCraft** to **Applications**.

<!-- To be tried: both files downloaded with a browser, the window of the disk image, the link to Applications, unpacking. -->

## The first time

The Mac says that it could not check the program, because we are not members of Apple's developer program. If you trust where your copy came from:

1. Close the message. Do not move the program to the Bin.
2. Open the **Apple menu**, then **System Settings**, then **Privacy & Security**, and scroll down to **Security**.
3. Beside the message about FantasyMapCraft, press **Open Anyway**. It is there for about an hour after you tried to open the program: if it
   is gone, double-click the program once more.
4. Confirm when the Mac asks again, with your password or Touch ID.

On macOS 11 and 12 this is in **System Preferences**, **Security & Privacy**, **General**.

The words and steps can differ between macOS versions. See [Apple's instructions](https://support.apple.com/en-us/102445) if these do not match your Mac. A newer copy may bring up the warning again.

<!-- To be tried on today's macOS: the names of the buttons, the order of the questions, and whether a new version asks again. -->

## Open a map and leave

Open a map with **File → Open map…** in the program. Double-clicking an `.fmap` in Finder does not open it yet.

The red button closes the window and ends the program. **Cmd-Q** and **Quit** in the Mac menu or Dock also quit. If edits are not saved, the program asks first. **Cancel** keeps it open.

Quit FantasyMapCraft before you log out, restart or shut down. While it is open, it can stop the Mac from doing that once, even with nothing to save.

<!-- To be tried: the red button, Cmd-Q, Quit in the menu and in the Dock, and logging out, each with unsaved edits and with none; Cancel; Quit twice. -->

## A newer version, and removing it

**Help → Update Software…** says whether there is a newer version and opens its page. To install it, save your map, quit, and drag the new FantasyMapCraft over the old one in Applications.

To remove it, drag it to the Bin.
Your maps stay: those saved where the program proposes, the settings and what is kept for recovery are in
`~/Library/Application Support/FantasyMapCraft` (in Finder: **Go**, **Go to Folder**).
