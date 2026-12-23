import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { defineConfig, loadEnv } from 'vite';

const root = import.meta.dirname;
const env = loadEnv('production', root);
// Set here so that the pages can use it as %VITE_URL%, also when only Vercel knows the address.
const url = env.VITE_URL || (process.env.VERCEL_PROJECT_PRODUCTION_URL ? `https://${process.env.VERCEL_PROJECT_PRODUCTION_URL}` : 'http://localhost:4173');
process.env.VITE_URL = url;

const NAME = env.VITE_NAME, REPO = `https://github.com/${env.VITE_REPO}`;
const named = (text) => text.replace(/%(VITE_\w+)%/g, (all, key) => process.env[key] ?? env[key] ?? all);
const plain = (html) => named(html).replace(/<[^>]+>/g, '').replace(/&amp;/g, '&').replace(/\s+/g, ' ').trim();
const escape = (text) => text.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;');
const json = (data) => `<script type="application/ld+json">${JSON.stringify(data).replace(/</g, '\\u003c')}</script>`;

/** Every guide is a body with a few lines about itself in a comment at the top. */
const guides = readdirSync(resolve(root, 'guides')).filter((f) => /^[^_].*\.html$/.test(f)).map((file) => {
  const text = readFileSync(resolve(root, 'guides', file), 'utf8');
  const about = Object.fromEntries([...text.slice(4, text.indexOf('-->')).matchAll(/^(\w+): (.+)$/gm)].map(([, k, v]) => [k, named(v)]));
  return { ...about, slug: file.replace('.html', ''), path: `/guides/${file.replace('.html', '')}` };
}).sort((a, b) => a.order - b.order);

const app = {
  '@type': 'SoftwareApplication', '@id': `${url}/#app`, name: NAME, url: `${url}/`,
  description: 'Desktop app and MCP server with which a coding agent writes, sees and fixes game animations.',
  applicationCategory: 'DeveloperApplication', operatingSystem: 'macOS, Windows, Linux',
  offers: { '@type': 'Offer', price: '0', priceCurrency: 'USD' },
  isAccessibleForFree: true, license: 'https://www.gnu.org/licenses/gpl-3.0.html',
  downloadUrl: `${url}/#download`, image: `${url}/social.jpg`, sameAs: [REPO],
  featureList: ['3D character animation', 'Creature and object animation', 'Sprite sheets from 3D clips', 'Skeletons for models without one', 'Export to Unreal Engine 5.8', 'Export to Godot 4', 'MCP server for coding agents'],
};

const questions = (html) => [...html.matchAll(/<summary>(.*?)<\/summary>\s*<p>([^]*?)<\/p>/g)].map(([, q, a]) => ({
  '@type': 'Question', name: plain(q), acceptedAnswer: { '@type': 'Answer', text: plain(a) },
}));

function pages() {
  return {
    name: 'pages',
    transformIndexHtml: {
      order: 'pre',
      handler(html, { path }) {
        const links = guides.map((g) => `<li><a href="${g.path}">${g.title}</a><p>${g.short}</p></li>`).join('\n');
        const slug = /\/guides\/([\w-]+)/.exec(path)?.[1];
        if (!slug) {
          const faq = html.slice(html.indexOf('<section class="faq'), html.indexOf('</section>', html.indexOf('<section class="faq')));
          return html.replace('<!-- guides -->', links).replace('<!-- data -->', json({
            '@context': 'https://schema.org',
            '@graph': [app, { '@type': 'WebSite', '@id': `${url}/#site`, name: NAME, url: `${url}/`, inLanguage: 'en' }, { '@type': 'FAQPage', mainEntity: questions(faq) }],
          }));
        }
        const guide = guides.find((g) => g.slug === slug);
        const data = {
          '@context': 'https://schema.org',
          '@graph': [
            { '@type': 'TechArticle', headline: guide.title, description: guide.description, image: `${url}${guide.image}`, datePublished: guide.date, dateModified: guide.date, inLanguage: 'en', mainEntityOfPage: url + guide.path, about: { '@id': `${url}/#app` }, author: { '@type': 'Organization', name: NAME, url: `${url}/` } },
            { '@type': 'BreadcrumbList', itemListElement: [{ '@type': 'ListItem', position: 1, name: NAME, item: `${url}/` }, { '@type': 'ListItem', position: 2, name: guide.title }] },
            app,
          ],
        };
        return readFileSync(resolve(root, 'guides/_layout.html'), 'utf8')
          .replace('<!-- body -->', html.slice(html.indexOf('-->') + 3))
          .replace('<!-- data -->', json(data))
          .replace('<!-- more -->', guides.filter((g) => g !== guide).map((g) => `<li><a href="${g.path}">${g.title}</a><p>${g.short}</p></li>`).join('\n'))
          .replace(/\{(\w+)\}/g, (all, key) => (guide[key] ? escape(guide[key]) : all));
      },
    },
    generateBundle() {
      const add = (fileName, source) => this.emitFile({ type: 'asset', fileName, source });
      const latest = guides.map((g) => g.date).sort().at(-1);
      add('robots.txt', `User-agent: *\nAllow: /\n\nSitemap: ${url}/sitemap.xml\n`);
      add('sitemap.xml', `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${[['/', latest], ...guides.map((g) => [g.path, g.date])].map(([p, d]) => `<url><loc>${url}${p}</loc><lastmod>${d}</lastmod></url>`).join('\n')}\n</urlset>\n`);
      const home = readFileSync(resolve(root, 'index.html'), 'utf8');
      add('llms.txt', `# ${NAME}

> Free, open source (GPL-3.0) desktop app and MCP server for macOS, Windows and Linux. A coding agent such as Claude Code, Codex, Cursor, Gemini CLI or VS Code writes a game animation as a text file of poses, gets pictures and measurements of the result, and corrects it. There is no motion model inside and no graphics card is needed.

## Guides

${guides.map((g) => `- [${g.title}](${url}${g.path}): ${g.short}`).join('\n')}

## Project

- [Source code](${REPO})
- [Downloads](${REPO}/releases/latest)
- [Example clips](${REPO}/tree/main/examples)

## Questions and answers

${questions(home.slice(home.indexOf('<section class="faq'))).map((q) => `### ${q.name}\n\n${q.acceptedAnswer.text}`).join('\n\n')}
`);
    },
  };
}

export default defineConfig({
  plugins: [pages()],
  build: {
    chunkSizeWarningLimit: 700,
    rolldownOptions: { input: { index: resolve(root, 'index.html'), ...Object.fromEntries(guides.map((g) => [g.slug, resolve(root, 'guides', `${g.slug}.html`)])) } },
  },
});
