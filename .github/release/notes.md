<img src="https://github.com/@REPO@/blob/@SHA@/.github/release/banner.png?raw=true" alt="Live DPS: see each operator's damage while you play the stage" width="100%">

<p align="center">
  <br>
  <a href="https://github.com/@REPO@/releases/download/android-latest/LiveDPS.apk"><img src="https://github.com/@REPO@/blob/@SHA@/.github/release/button.png?raw=true" alt="Download for Android" width="300"></a>
  <br>
  <sub>Android 7 or newer, 64-bit · @SIZE@ · no GitHub account needed</sub>
</p>

Live DPS reads your screen while you play Arknights, sees who is on the field and whose skill is on, and shows their estimated skill damage in a small panel over the game. The pictures are read on your phone and never sent anywhere.

<p align="center">
  <img src="https://github.com/@REPO@/blob/@SHA@/.github/release/screens.png?raw=true" alt="The app's two main screens: your squad, and the live numbers during a battle" width="520">
  <br>
  <sub>Example numbers</sub>
</p>

## Install

1. Tap **Download for Android** above, then open the file.
2. If Android asks, allow installs from your browser and tap **Install**. Updates install over the old version.
   - **It won't install over your old version?** The app got a new signing key on December 23, 2026. Uninstall the old version once, install this one, and add your squad again. Later updates install normally.
3. Open the app and download the game data. It's about 4 MB, and only needed the first time.

## Use it in a stage

1. Pick the stage, then its boss or the enemy you want damage worked out against.
2. Add the operators you're bringing. They start fully upgraded: tap one to set your own build.
3. Tap **Start live**. The first time, allow "Display over other apps" and notifications. Android asks about screen sharing every time.
4. Open Arknights and start the stage. The panel appears at the left edge.

**On the panel:** drag its top bar to move it, and tap the bar to fold it. If the boss changes form, tap **Switch**; a new try starts in the first form again. Taps anywhere else go through to the game. You can change its size in the app.

<details>
<summary><b>Something not working?</b></summary>
<br>

- **"Display over other apps" is greyed out:** open Settings > Apps > Live DPS, tap the three dots and choose "Allow restricted settings".
- **It stopped when the phone locked:** newer Android versions end screen sharing then. Tap **Start live** again.
- **An operator shows "–":** only skills are counted, so the number appears when the skill turns on.
- **It asks for the game data again after an update:** the new version needs newer data. Download it once more.
- **A skill isn't counted:** the panel may be covering that operator's health bar. Drag it out of the way, or tap its top bar to fold it.

</details>

> [!NOTE]
> This is a test build, and live mode on phones is new. The numbers are estimates worked out from the game's data, because Arknights doesn't show damage.

<sub>Latest change: @CHANGE@ (<a href="https://github.com/@REPO@/commit/@SHA@">@SHORT@</a>). Fan project, not affiliated with Hypergryph or Yostar.</sub>
