# PS5 homebrew catalog preparation

## Status

The active game is a Bevy desktop project. No native PS5 executable or console verification is available. This document prepares a future community catalog submission; it does not claim PS5 support or Sony certification.

Target source repository: https://github.com/Dequanjae/AL67X-Simulator-Expanded-and-Enhanced-Edition

## Release blockers

1. Establish a native PS5 toolchain and platform integration for Rust, Bevy/wgpu graphics, windowing, audio, input, filesystem, and saves. Upstream Rust platform support and wgpu documentation do not document a PS5 target/backend; this is not proof that private ports are impossible. An ELF payload SDK is not evidence of an installed native-title build.
2. Build a genuine installed PS5 title containing `eboot.bin` and `sce_sys/param.json`. Test startup, rendering, controller input, audio, gameplay, and save/update persistence on the intended console environment.
3. Confirm the permanent title ID and redistribution license. The existing `apps/<TITLEID>.json` is incomplete JSON and contains example URLs and a placeholder hash. It currently names `ALEX90210` and `GPL-3.0`; confirm those choices rather than treating a template as approval. The general ID rule is four uppercase letters plus five digits; the guide's discovery section specifically expects `PPSA` IDs. Check uniqueness and resolve this distinction before committing an identity.
4. Confirm rights to redistribute all bundled artwork, audio, models, and source. Do not upload `save_data/`, `target/`, local screenshots, credentials, or unrelated scratch files.

## Packaging and publication

- Use the real native build's `sce_sys/param.json`, not a guessed stub. Commit its release copy and increase `contentVersion` (`NN.NNN.NNN`) for every release.
- Package one top-level `<TITLEID>/` directory with the native executable and required resources into a ZIP. Do not rename a Linux executable to `eboot.bin`.
- Provide a square PNG/JPEG/WebP icon at a pinned HTTPS URL: at least 256×256, recommended 512×512, at most 2 MiB. The existing SVG must be converted before use as a catalog icon.
- Publish the ZIP as a GitHub release asset under a new version tag. A draft, repository file, or CI artifact is not sufficient. Never replace an already listed asset.
- Compute SHA-256 from the final ZIP. The catalog record must use the real release URL and digest, the exact source repository URL, and a version matching the release tag (optionally without leading `v`).
- Confirm category: `pc-ports` may fit the desktop game's port; check the catalog definitions before choosing.
- In a checkout of the catalog, run `python3 -m catalog check` and `python3 -m catalog verify <TITLEID>`. Submit only the app record from the owning account after the release is genuinely ready.

## Local checks

From the project root:

```sh
python3 tools/ps5/test_validator.py
python3 tools/ps5/validate_ps5_zip.py "$ARTIFACT_ZIP" --title-id "$TITLE_ID" --previous-content-version "$PREVIOUS_CONTENT_VERSION"
```

Omit `--previous-content-version` for the first release. The validator reads ZIP contents without extraction, checks root identity, required files, unsafe paths, duplicate entries, metadata/version syntax, and obvious executable mismatches. Raw ELF rejection is a conservative local policy against accidentally publishing a desktop binary or payload; these checks are not a native executable verifier.

Exit 1 means rejected packaging. Exit 2 means structural checks completed but native provenance and console verification remain required. There is deliberately no native-compatibility success exit. The tool does not validate icon content, catalog schema, remote release identity, title-ID availability, or asset rights. The test runner uses explicitly invalid temporary fixtures, never a distributable native package.

## Authoritative references

- Submission: https://github.com/darkxex/ps5-homebrew-catalog/blob/main/docs/submitting.md
- Metadata: https://github.com/darkxex/ps5-homebrew-catalog/blob/main/docs/metadata.md
- Artifact formats: https://github.com/darkxex/ps5-homebrew-catalog/blob/main/docs/artifact-formats.md
- Versioning: https://github.com/darkxex/ps5-homebrew-catalog/blob/main/docs/versioning.md
- Rust targets: https://doc.rust-lang.org/rustc/platform-support.html
- wgpu: https://github.com/gfx-rs/wgpu
- Payload SDK (not an installed-title solution): https://github.com/ps5-payload-dev/sdk

Recheck upstream requirements before publishing. A reservation is possible without a release, but requires a deliberate permanent identity; no reservation is created by these files.
