## F-Droid storefront — AL67X Simulator

This checklist separates upstream listing content from an Android release or F-Droid publication.

### Current checkout
- Upstream English listing: `fastlane/metadata/android/en-US/`
- Android manifest, package ID, version code, Gradle project, and APK: not present/confirmed in this checkout.
- Android Rust target and Android build toolchain: not installed in the checked environment.
- Source repository has no confirmed root license. The game assets also need a distribution-rights audit.
- English storefront text and two graphics are prepared: `title.txt`, `short_description.txt`, `full_description.txt`, `images/icon.png` (512×512), and `images/featureGraphic.png` (1024×500).
- No verified Android release changelog, translations, trailer, or genuine Android screenshots are available. The 16:9 project title art is branding, not a gameplay screenshot.
- Nothing here confirms an official F-Droid listing or self-hosted repository.

### Before a submission
1. Establish and build a real Android release. Record the manifest package ID and version code; `Cargo.toml`'s crate name/version are not substitutes.
2. Confirm the project-wide code license and audit licenses/redistribution rights for every shipped asset.
3. Add authentic device screenshots and a real feature graphic; do not label desktop captures as Android screenshots.
4. Add a changelog only for an actual Android version code. Add translated listings only when reviewed translations exist.
5. Prepare a separate F-Droid `fdroiddata` build recipe for the confirmed package ID, source revision/tag, and reproducible build process; follow F-Droid's submission process.

### References
- https://f-droid.org/docs/All_About_Descriptions_Graphics_and_Screenshots/
- https://f-droid.org/docs/Submitting_to_F-Droid_Quick_Start_Guide/
- https://f-droid.org/docs/Inclusion_Policy/
