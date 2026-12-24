// The panel that connects coding agents.

import { fill, h, sign, tool } from './dom.js';
import { t } from './language.js';
import { failed } from './errors.js';

const { invoke } = window.__TAURI__.core;

const PROBLEMS = {
  temporary: () => t('First move Animwright to the Applications folder, and open it from there.'),
  unreadable: (path) => t('{path} could not be read, and was left as it is. Add Animwright by hand with the settings below.', { path }),
  foreign: (path) => t('{path} already has something else named animwright. Move it and try again.', { path }),
  file: (path) => t('No access to {path}.', { path }),
  terminal: () => t('The terminal did not open. Start the agent yourself in the folder of the character.'),
  missing: () => t('This agent was not found on the computer.'),
};

const on = (agent) => agent.state === 'on';

/** Names of the agents that know Animwright. */
export const connected = async () => (await invoke('agents')).filter(on).map((a) => a.name);

/**
 * Lists the agents of this computer with a button for each.
 * `open` says whether a character is open, so that an agent can start in its folder.
 * `changed` gets the names of the connected ones whenever they may have changed.
 */
export async function panel(place, { open, copy, changed }) {
  const problem = h('p', { cls: 'warn', role: 'alert', hidden: true });
  const act = (work) => async (event) => {
    const button = event.currentTarget;
    button.disabled = true;
    problem.hidden = true;
    try {
      await work();
    } catch (error) {
      failed(error);
      problem.textContent = PROBLEMS[error.kind]?.(error.path) ?? error.text ?? String(error);
      problem.hidden = false;
    } finally {
      button.disabled = false;
    }
  };
  const again = async () => {
    const all = await invoke('agents');
    changed(all.filter(on).map((a) => a.name));
    const row = (agent) => {
      const ready = on(agent);
      const connect = act(async () => { await invoke('connect_agent', { id: agent.id }); await again(); });
      return h('div', { cls: 'r' },
        ready ? sign('ok', t('Connected'), 'good', t('If the agent was open already, start it again')) : sign(agent.state === 'broken' ? 'bad' : 'agent', agent.state === 'broken' ? t('Has to be connected again') : t('Not connected'), agent.state === 'broken' ? 'warn' : 'm', agent.state === 'broken' ? t('Animwright has moved to another folder') : ''),
        h('span', { cls: 'grow' }, agent.name),
        ready && tool('close', t('Disconnect'), t('Remove Animwright from {agent}', { agent: agent.name }), act(async () => { await invoke('disconnect_agent', { id: agent.id }); await again(); })),
        ready && open && agent.launches && h('button', { type: 'button', cls: 'b p', 'data-tip': t('Opens a terminal in the folder of this character. If the agent asks whether to trust the folder, agree.'), onclick: act(() => invoke('launch_agent', { id: agent.id })) }, t('Start')),
        !ready && h('button', { type: 'button', cls: 'b p', onclick: connect }, t('Connect')));
    };
    const found = all.filter((a) => a.found || a.state !== 'off');
    fill(place, found.length ? found.map(row) : h('p', {}, t('Claude Code, Codex, Cursor, Gemini CLI and VS Code were not found on this computer. Install any of them and open this window again.')), problem, manual);
  };
  const manual = h('details', {}, h('summary', {}, t('Another agent')));
  manual.addEventListener('toggle', async () => {
    if (!manual.open || manual.children.length > 1) return;
    const code = JSON.stringify({ mcpServers: { animwright: { command: await invoke('program'), args: ['mcp'] } } }, null, 2);
    manual.append(h('p', {}, t('Add this to the MCP settings of your agent:')), h('pre', {}, code), h('div', { cls: 'buttons' }, h('button', { type: 'button', cls: 'b', onclick: () => copy(code) }, t('Copy'))));
  });
  await again();
}
