# Security

Please report a vulnerability privately: open the repository's **Security** tab and press **Report a vulnerability**. Do not open a public issue for it.

Fixes go into the newest version only.

What is worth knowing about how Animwright works:

- It runs on your computer and opens no network port. The app asks GitHub whether there is a new version, and installs one only if its signature is right. The window and the agent's server meet in the `.animwright` folder beside the character.
- Connecting an agent adds Animwright to that agent's own settings. `docs/usage.md` lists the files.
- The agent you connect has its own permissions. Animwright does not limit what the agent does outside of Animwright.
- Model files come from many places. A model that crashes Animwright, or makes it write outside the folder it was given, is worth a report.
