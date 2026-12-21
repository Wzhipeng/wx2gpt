# macOS release checklist

The source installer builds for the current Mac. A DMG named `local` or `unnotarized` is not a public release. Keep signing and notarization credentials in the maintainer's Keychain.

1. Start with a clean checkout on Apple silicon. Run the [build checks](../../README.md#build). Confirm that the package version matches `Info.plist` and that the build number increased.
2. Set `DEVELOPER_ID_APPLICATION` to the Developer ID Application identity and `NOTARY_PROFILE` to a saved notarytool Keychain profile. Run `./packaging/macos/build.sh` with the default target directory. Verify the app signature and the expected team before submission.

   The build bundles the official OpenAI `tunnel-client` v0.0.23 for Dot through [tunnel-client.sh](../../packaging/macos/tunnel-client.sh). It downloads the release archive once (cached in the target directory), checks the archive's and the helper's SHA-256, and extracts only the helper and its license files; no binary is kept in git. For an offline build, set `WX2GPT_TUNNEL_CLIENT_ARCHIVE` to a local copy of the same archive. The helper is signed as `org.wx2gpt.desktop.tunnel-client`, its final hash is written to `Info.plist` as `WX2GPTTunnelClientSHA256`, and only then is the app signed. Don't change the bundle after that; the app refuses a changed helper.
3. Sign and submit the disk image using the [Apple notarization workflow](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution). Run these commands only for an approved release. Stop on any failure. Check for an **Accepted** result before stapling.

```sh
set -eu
: "${DEVELOPER_ID_APPLICATION:?}" "${NOTARY_PROFILE:?}"
version=$(plutil -extract CFBundleShortVersionString raw packaging/macos/Info.plist)
cd target/package
base="wx2gpt-$version-macos-arm64"
image="$base-unnotarized.dmg"
codesign --timestamp --sign "$DEVELOPER_ID_APPLICATION" "$image"
xcrun notarytool submit "$image" --keychain-profile "$NOTARY_PROFILE" --wait
```

4. Staple the ticket, validate the image and create the final checksum in the same shell.

```sh
xcrun stapler staple "$image"
xcrun stapler validate "$image"
spctl --assess --type open --context context:primary-signature --verbose "$image"
hdiutil verify "$image"
mv "$image" "$base.dmg"
shasum -a 256 "$base.dmg" > "$base.dmg.sha256"
```

5. On a clean Mac, download the image, verify its checksum, install in Applications and open it with Gatekeeper enabled. Confirm no pairing or project access, all switches off, both languages, expired QR recovery, pairing and a final `/ask safe Reply OK` response. Check adding and revoking a disposable conversation, quitting and upgrading in place.
6. Distribute only the verified `$base.dmg` and matching `$base.dmg.sha256`. Exclude local profiles, logs, credentials, earlier checksums and test packages.
