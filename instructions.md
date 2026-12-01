# Installing Paint on your Mac

**You need:** a Mac with Apple silicon (M1 or later) running macOS 11 or later. Intel Macs aren't supported.

## Install

1. Double-click the Paint disk image (`.dmg`) to open it.
2. Drag **Paint** onto the **Applications** folder.
3. Open Paint from Applications.

## If macOS blocks Paint

1. Click **Done** on the warning.
2. Open **System Settings → Privacy & Security**.
3. Scroll down, click **Open Anyway** next to the message about Paint, and enter your password.

You only need to do this once.

## Why you see a warning

Apple charges developers US$99 a year to sign and check apps. Paint isn't signed by Apple, so macOS says it couldn't verify the app is free of malware. That means Apple hasn't checked Paint. It doesn't mean anything harmful was found. The steps above allow Paint only. They don't turn off your Mac's security for anything else, so leave your other security settings as they are.

Paint is an independent project, not affiliated with Microsoft or Apple.

## Uninstall

Quit Paint, then double-click **Uninstall Paint.command** on the disk image, or run:

```
sh /Applications/Paint.app/Contents/Resources/uninstall.sh
```
