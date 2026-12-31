# Package registry

NMS ships with a pinned registry and can refresh it independently of the app. The register describes compatible packages for existing runtimes. Support for a new file format or inference engine requires changes to NMS or the runtime.

## Add or revise a package

Edit [packages.json](packages.json) and increase the sequence. Each variant identifies a Hugging Face repository, its full immutable commit, a display name and its primary file. Each file has an exact path, byte count and SHA-256 from the pinned Hub tree. A companion may specify its own repository and full commit. NMS keeps each file under its source repository path.

- Use the `parts` array for numbered GGUF shards in load order. Exclude the primary shard from this array.
- Define separate `llama` and `strata` layouts when their files differ. List alternatives in the relevant role group. A required role uses the first entry as its default.
- Keep projectors, PLE, drafts, Strata MTP, Strata Vision and Loop weights in their respective groups. A GGUF PLE file supplying the second numbered shard belongs in a PLE group. NMS checks the split metadata and PLE geometry before creating that layout.
- Keep the publishable registry complete. Removing a variant from the feed removes its catalog selection from the next update. Saved profiles and accepted transfer plans keep their paths and revision.

Run `node registry/sign.mjs registry/packages.json` to verify every file against the pinned Hub trees. NMS also checks these identities when starting a package download. A transfer that was paused after an update uses its saved registry revision. Old signed snapshots remain in the local app data for that purpose.

The initial catalog includes the existing ISTA variants, Orca variants, native Strata Qwen4 packages and Muse Glimmer variants. Existing discovery remains available for models outside the register. A model imported from disk is identified by its bytes. NMS checks each selected dependency again before setting up the profile.

## Publish registry data separately

The **Publish signed package registry** workflow validates the source data and updates `package-registry/package-registry.json` on GitHub. It can run independently of the Windows build. Configure a protected `package-registry` environment with the Ed25519 PKCS#8 private PEM as `NMS_REGISTRY_SIGNING_KEY`. Set the repository variable `NMS_REGISTRY_PUBLIC_KEY` to the corresponding raw 32-byte public key encoded in Base64. Windows builds embed this verification key. Keep the signing key out of the repo and separate from the installer signing key.

After the workflow publishes a register, NMS checks it at startup and periodically. Users can select **Update package registry** under **Settings → Package registry and model storage**. Invalid signatures, inconsistent sequences and rollbacks are rejected. A copy of the last accepted snapshot remains available offline.

## Local desktop acceptance test

Use an isolated build with `package-registry-test,tauri/custom-protocol`, a test-only verification key, and a distinct Tauri app identifier. Place the resulting executable at `build/package-registry-test/Nemory Model Server Test.exe` and the matching test keys in `key.pem` and `public.txt` in the same directory. Run `node registry/desktop-smoke.mjs`.

The test opens the catalog before submitting the signed update. It verifies detection and installation of a real three-part GGUF package with the same running executable, then exercises renamed local files and storage cleanup. The fixture keeps its own model folder, settings, ports and cache. It uses no installed runtime or GPU. The test-only feed is confined to the loopback interface and is unavailable in production builds.

## Shared model storage

NMS retains one verified file on filesystems that support hard links, while keeping the original model and runtime paths. Downloading the same bytes elsewhere can then reuse the existing file. **Consolidate downloaded copies** previews existing copies with recorded identities and verifies their bytes before merging them. Stop the local server and wait for downloads to finish before consolidating copies.

**Clean up model storage** shows how much verified data has no remaining path. NMS checks the preview again before freeing it. Files referenced by another path and files without recorded provenance are kept. Manage interrupted downloads under **Downloads**. Original paths and manually added model folders can be backed up with normal file tools.
