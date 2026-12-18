
## Installing

Nagi runs on Apple silicon Macs (macOS 13 or later).

1. Download `Nagi-<version>-arm64.dmg.zip`, unzip it, open the disk image and drag Nagi to Applications. (`Nagi-<version>-arm64-app.zip` holds just the app.)
2. Nagi is not signed with an Apple Developer ID, so macOS blocks the first launch. Open it once, then go to **System Settings › Privacy & Security** and choose **Open Anyway**. Or, in a terminal:

   ```sh
   xattr -dr com.apple.quarantine /Applications/Nagi.app
   ```

To check a download, compare it with `checksum.txt`:

```sh
shasum -a 256 -c checksum.txt --ignore-missing
```
