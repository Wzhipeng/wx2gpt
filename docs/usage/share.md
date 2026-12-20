# Send to your WeChat

The Mac selects a batch of local files. Your paired account confirms the
batch in a direct message. The command sends the files in order and exits.
This command is independent of Codex, Dot and the normal chat loop.

## Send a batch

1. Quit the wx2gpt menu bar app and stop any other consumer of the same
   WeChat binding. Do not send unrelated requests while a transfer is pending.
2. Review the exact files you want to send. Each must be a regular file
   owned by you with no group or other permissions and only one hard link.
   Use copies if you need to change the permissions.
3. Run the command in Terminal. This example uses the installed app and
   files in your current directory.

```sh
chmod 600 note.txt photo.jpg update.mp3 clip.mp4
/Applications/wx2gpt.app/Contents/MacOS/wx2gpt share --desktop --live note.txt photo.jpg update.mp3 clip.mp4
```

Use `--desktop` for a QR pairing made in wx2gpt. Use `--legacy` instead
for an existing OpenClaw binding. That mode reads the binding files once
and does not run OpenClaw. From a source build use `target/release/wx2gpt`.

4. Copy the newly printed `/receive CODE` line into the paired bot's chat
   within five minutes. Send it once as plain text without quoting.
5. Check the actual items on your phone, including playback. Restart the
   menu bar app or foreground gateway if you need normal chat again.

A confirmation works only for that running process. A stopped or expired
offer cannot be resumed. Use Ctrl-C to cancel before confirming. Commands
in chat cannot choose a file path, destination or recipient.

## Supported items

| Extension | WeChat presentation |
| --- | --- |
| `.txt` | Filtered UTF-8 message, 1 to 1,500 characters |
| `.png`, `.jpg`, `.jpeg` | Image |
| `.mp4` | Video. Use H.264 and AAC for compatibility. |
| `.mp3` | Playable file attachment named `wx2gpt-audio.mp3` |
| `.silk` | Native voice message. Supply Tencent SILK v3 with a 0x02 prefix, 24 kHz mono, 20 ms frames and up to 60 seconds. |

The app accepts already encoded media and does not transcode. MP3 files
and voice notes are separate options. Native voice display can depend on
the account and client. A text file cannot be renamed to create audio.
Review binary contents and metadata for private data before sharing.

Send 1 to 5 files per batch, up to 16 MiB per media item and 24 MiB total.
The sender checks file headers and size. It cannot verify that every phone
can decode the selected file. The gateway's text filter applies to text
only. The app keeps the batch in memory and never forwards your local paths.

## Delivery

`confirmed` means the server returned a positive message ID. It does not
prove the receiving device displayed the item. A missing response or ID
leaves delivery uncertain. Check your phone before starting a new offer.
An item failure does not undo earlier sends. Remaining items can still
send while the owner message is fresh. Individual items are never retried.
See [security and delivery](../security.md) for trust boundaries.
