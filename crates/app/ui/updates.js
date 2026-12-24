// A new version of the app: a button appears in the header, and one click installs it.

import { fill, h } from './dom.js';
import { t } from './language.js';

const { invoke, Channel } = window.__TAURI__.core;
const OFTEN = 6 * 60 * 60 * 1000;

/** Looks for a new version now and every few hours. Without a connection it stays silent. */
export function watch(place, failed) {
  let busy = false;
  const look = async () => {
    if (busy) return;
    // Without a connection there is nothing to tell the person.
    const news = await invoke('find_update').catch((error) => { console.error(error); });
    if (news === undefined || busy) return;
    fill(place, news && h('button', { type: 'button', cls: 'b p', 'aria-label': t('Update to {version}', { version: news.version }), 'data-tip': t('Downloads the new version and restarts Animwright. Your clips stay as they are.'), onclick: install }, t('Update to {version}', { version: news.version })));
  };
  const install = async (event) => {
    const button = event.currentTarget;
    const name = button.textContent;
    busy = true;
    button.disabled = true;
    button.textContent = t('Downloading…');
    const progress = new Channel();
    progress.onmessage = (percent) => { button.textContent = percent < 100 ? t('Downloading {percent}%', { percent }) : t('Installing…'); };
    try {
      await invoke('install_update', { progress });
    } catch (error) {
      console.error(error);
      busy = false;
      button.disabled = false;
      button.textContent = name;
      failed(t('The update failed. Check the connection and try again. The current version keeps working.'));
    }
  };
  look();
  setInterval(look, OFTEN);
}
