**New in 0.4.0:** your agent opens the app on the clip it has just made. The launch screen offers the character the agent worked on last, you can choose a whole project folder and the app finds the character in it, and a character in a temporary folder can be saved to Documents. The button for a new version now shows on the launch screen too.

**Mac:** download `Animwright-Mac.dmg`, drag Animwright to Applications and open it. Apple has not checked this build, so macOS refuses the first time: open System Settings, Privacy & Security, and press "Open Anyway" at the bottom.

**Windows:** run `Animwright-Windows.exe`. If SmartScreen stops it, press "More info", then "Run anyway".

**Linux:** `sudo apt install ./Animwright-Linux.deb`

Then connect your agent (Claude Code, Codex, Cursor, Gemini CLI or VS Code) with the button beside its name and pick a character. No Rust or terminal is needed.

If you have version 0.2.0 or later, press the button with the new version at the top right instead (in 0.2.0 and 0.3.0 it appears once a character is open): the app updates itself.

If you have Aviato 0.1.0, which is what this app was called before, install this version and remove the old app. Characters, versions and connected agents carry over when Animwright starts.
