# Tags and releases

Publish a release only when the user asks for one. Pushing commits doesn't make a release.

## Numbers

- Releases are numbered `v1`, `v2`, `v3` and so on. There are no minor or patch numbers: a small fix gets the next number too.
- The tag is the number (`v1`), and the title of the release is `AmberEQ v1`.
- Cargo and the properties of the Windows file need three numbers, so `version` in [Cargo.toml](../../Cargo.toml) is `1.0.0` for v1 and `2.0.0` for v2. The other two stay 0.
- `VERSION` in [protocol.rs](../../crates/eq-bridge/src/protocol.rs) is not related. It only changes with the layout of the shared memory.
- Never move or reuse a tag that was pushed, and don't replace the files of a published release. If something is wrong, publish the next number.

## Files

| File | Contents |
| --- | --- |
| `amber-eq.exe` | The app, with the plugin inside. Keep the name: automatic start and existing shortcuts point to it. Until v2 it was `rust-eq.exe` ([what happens to those](../features/background.md#starting)) |
| `amber-eq.exe.sig` | The signature, 64 bytes. Without it, installed apps don't offer to install the version. Written by [sign-release.sh](../../scripts/sign-release.sh) |
| `THIRD-PARTY-LICENSES.txt` | The licenses of all Rust crates in the app, which have to be passed on with it. Written by [licenses.py](../../scripts/licenses.py) |

The exe has no certificate for Windows, so Windows may warn before the first start. The README says so.

## The key

[Updates](../features/background.md#new-versions) are only installed if they are signed with the private key that belongs to [release-key.der](../../crates/eq-gui/assets/release-key.der).

- The private key is `~/.config/amber-eq/release-key.pem` on the computer of the owner, or `AMBER_EQ_KEY`. It must never get into the repository, a release, a log or a chat. Whoever has it can make updates that every installed app accepts.
- If it is lost, installed apps can't be updated by the button anymore. Then make a new key as below, and tell the users in the notes to download the next version by hand. If someone else may have it, do the same at once.

  ```sh
  openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out release-key.pem
  openssl pkey -in release-key.pem -pubout -outform DER -out crates/eq-gui/assets/release-key.der
  ```

- Only sign files that are published. A signature stays valid forever.

## Steps

`N` is the new number.

1. **Version:** Set `version = "N.0.0"` in `Cargo.toml` and run `cargo update --workspace --offline`, which updates `Cargo.lock`.
2. **Checks:** Everything in [When a change is done](build-and-test.md#when-a-change-is-done), for all crates and on both systems. Then commit as `chore: release vN`, so that the files are built from a clean tree.
3. **Files:**

   ```sh
   scripts/build-windows.sh
   scripts/licenses.py
   strings dist/amber-eq.exe | grep -F "$HOME"             # must print nothing
   strings dist/amber-eq.exe | grep -F 'rust-eq-dev'       # must print nothing
   scripts/sign-release.sh N
   ```

   `windows-cargo.sh` removes the paths of this computer from the exe. If one of the two commands prints something, don't publish the file. The second one finds a build for [trying out updates](../features/background.md#installing-one).
4. **Try it:** Start the app with `scripts/windows-dev-run.sh` and look at it. Check that the properties of the exe show the version `N.0.0`. The script builds once more, which can change the file, so run `scripts/sign-release.sh N` again afterwards.
5. **Push and tag:**

   ```sh
   git push origin main
   git tag -a vN -m "AmberEQ vN"
   git push origin vN
   ```

6. **Release:** Write the notes to a file and publish. `gh` needs `gh auth login` once.

   ```sh
   gh release create vN dist/amber-eq.exe dist/amber-eq.exe.sig dist/THIRD-PARTY-LICENSES.txt \
       --repo err0rless/AmberEqualizer --verify-tag --title "AmberEQ vN" --notes-file NOTES.md
   ```

7. **Afterwards:** Download the exe from the release and compare its `sha256sum` with `dist/amber-eq.exe`. Update an installed older version with the button. From v4 to v5 this worked. The link in the README, `releases/latest`, now leads to the new release.

## Notes of a release

- In English and for users: what is new, what was fixed, and what they have to do. `git log --format=%s vM..vN` lists the commits since the release before, `vM`. Leave out refactoring, tests and documents.
- Name what wasn't verified if it matters to users ([known-issues.md](../known-issues.md)).
- End with the SHA-256 of `amber-eq.exe`.
- The rules for commits hold here too: no AI agent as an author and no "generated with" line.
