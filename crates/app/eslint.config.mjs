// The window has no build step, so this is what reads its code before a person runs it.
// eslint -c crates/app/eslint.config.mjs crates/app/ui

/** What the window uses of the browser. A name that is not here is a typo, or is added on purpose. */
const BROWSER = [
  'window', 'document', 'console', 'location', 'localStorage', 'sessionStorage', 'navigator', 'matchMedia',
  'setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'requestAnimationFrame', 'performance',
  'devicePixelRatio', 'innerWidth', 'innerHeight', 'addEventListener', 'getComputedStyle',
  'Image', 'ResizeObserver', 'TextDecoder', 'structuredClone',
];

export default [
  { ignores: ['**/vendor/**'] },
  {
    files: ['**/*.js'],
    languageOptions: {
      ecmaVersion: 2024,
      sourceType: 'module',
      globals: Object.fromEntries(BROWSER.map((name) => [name, 'readonly'])),
    },
    linterOptions: { reportUnusedDisableDirectives: 'error' },
    rules: {
      'no-undef': 'error',
      'no-shadow': 'error',
      'no-unused-vars': 'error',
      'no-unreachable': 'error',
      'no-dupe-keys': 'error',
      'no-dupe-args': 'error',
      'no-dupe-else-if': 'error',
      'no-duplicate-case': 'error',
      'no-const-assign': 'error',
      // An empty handler is how an error disappears.
      'no-empty': 'error',
      'no-empty-function': 'error',
    },
  },
];
