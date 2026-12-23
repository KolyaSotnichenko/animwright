# The page

The landing page and the guides, built with Vite and three.js. Vercel builds this folder.

```
npm install
npm run dev
```

- `.env` holds the name of the app, the repository and the names of the release files. Set `VITE_URL` when the page moves to its own domain: the canonical addresses, the sitemap and the structured data follow it. Without it the build takes the address of the Vercel project.
- `index.html` is the page. `src/film.js` is the part with the knight, `src/cast.js` the examples, `src/scene.js` what they share.
- `guides/` has one file for each guide, with its title, description and date in the comment at the top. A new file is added to the page, the sitemap and `llms.txt` by itself.
- `models/` makes `public/models`, `public/sprites.webp` and `src/clips.json` from the examples of this repository. Run it when an example changes.
- The download buttons lead to `releases/latest/download/<name>`, so a new release needs no change here.
