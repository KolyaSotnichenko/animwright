// The panel that connects coding agents.

import { fill, h, sign, tool } from './dom.js';

const { invoke } = window.__TAURI__.core;

const PROBLEMS = {
  temporary: () => 'Спершу перетягни Aviato в папку «Програми» й відкрий звідти.',
  unreadable: (path) => `Не вдалося прочитати ${path}. Файл лишився без змін. Додай Aviato вручну, налаштування нижче.`,
  foreign: (path) => `У ${path} вже лежить щось інше з назвою aviato. Перенеси це й спробуй ще раз.`,
  file: (path) => `Немає доступу до ${path}.`,
  terminal: () => 'Не вдалося відкрити термінал. Запусти агента сам у папці персонажа.',
  missing: () => 'Цього агента не знайдено на комп’ютері.',
};

const on = (agent) => agent.state === 'on';

/** Names of the agents that know Aviato. */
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
        ready ? sign('ok', 'Підключено', 'good', 'Якщо агент уже був відкритий, запусти його ще раз') : sign(agent.state === 'broken' ? 'bad' : 'agent', agent.state === 'broken' ? 'Треба підключити ще раз' : 'Не підключено', agent.state === 'broken' ? 'warn' : 'm', agent.state === 'broken' ? 'Aviato переїхав у іншу папку' : ''),
        h('span', { cls: 'grow' }, agent.name),
        ready && tool('close', 'Відключити', `Прибрати Aviato з ${agent.name}`, act(async () => { await invoke('disconnect_agent', { id: agent.id }); await again(); })),
        ready && open && agent.launches && h('button', { type: 'button', cls: 'b p', 'data-tip': 'Відкриє термінал у папці цього персонажа. Якщо агент спитає, чи довіряти папці, погодься.', onclick: act(() => invoke('launch_agent', { id: agent.id })) }, 'Запустити'),
        !ready && h('button', { type: 'button', cls: 'b p', onclick: connect }, 'Підключити'));
    };
    const found = all.filter((a) => a.found || a.state !== 'off');
    fill(place, found.length ? found.map(row) : h('p', {}, 'На цьому комп’ютері не знайдено Claude Code, Codex, Cursor, Gemini CLI чи VS Code. Встанови будь-який із них і відкрий це вікно знову.'), problem, manual);
  };
  const manual = h('details', {}, h('summary', {}, 'Інший агент'));
  manual.addEventListener('toggle', async () => {
    if (!manual.open || manual.children.length > 1) return;
    const code = JSON.stringify({ mcpServers: { aviato: { command: await invoke('program'), args: ['mcp'] } } }, null, 2);
    manual.append(h('p', {}, 'Додай це в налаштування MCP свого агента:'), h('pre', {}, code), h('div', { cls: 'buttons' }, h('button', { type: 'button', cls: 'b', onclick: () => copy(code) }, 'Скопіювати')));
  });
  await again();
}
