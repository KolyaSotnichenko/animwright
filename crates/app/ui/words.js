// Everything the window says about engine names.

export const PARTS = {
  hips: 'Таз', spine: 'Поперек', chest: 'Груди', head: 'Голова', weapon: 'Зброя',
  body: 'Тулуб', root: 'Уся фігура', leg_r: 'Права нога', leg_l: 'Ліва нога', thigh_r: 'Праве стегно', thigh_l: 'Ліве стегно', shin_r: 'Права гомілка', shin_l: 'Ліва гомілка',
  upper_arm_r: 'Праве плече', lower_arm_r: 'Правий лікоть', hand_r: 'Права кисть',
  upper_arm_l: 'Ліве плече', lower_arm_l: 'Лівий лікоть', hand_l: 'Ліва кисть',
  upper_leg_r: 'Праве стегно', lower_leg_r: 'Праве коліно', foot_r: 'Права стопа', toes_r: 'Права стопа, носок',
  upper_leg_l: 'Ліве стегно', lower_leg_l: 'Ліве коліно', foot_l: 'Ліва стопа', toes_l: 'Ліва стопа, носок',
};

export const ROWS = { arm_r: 'Права рука', weapon: 'Зброя', arm_l: 'Ліва рука', foot_r: 'Права стопа', foot_l: 'Ліва стопа',
  hand_r: 'Пальці правої', hand_l: 'Пальці лівої', face: 'Обличчя', cloth: 'Тканина' };

export const CHECKS = {
  hit: ['Влучання', 'Кадр, на якому зброя чи частина тіла, що б’є, рухається найшвидше. Допускається різниця в один кадр.', 'hit'],
  force: ['Сила удару', 'Швидкість найшвидшого іншого руху тієї ж частини, у відсотках від удару. Якщо вона майже така сама, удар слабкий.', 'power'],
  slide: ['Ковзання стоп', 'Наскільки стопа зсувається, поки стоїть на землі.', 'foot'],
  ground: ['Нижче підлоги', 'Наскільки тіло чи зброя провалюється під підлогу.', 'floor'],
  turn: ['Ривки', 'Найбільший поворот кістки за один кадр.', 'jerk'],
  reach: ['Крок у межах ноги', 'Наскільки ціль стопи далі, ніж дістає нога.', 'reach'],
};

const number = (value, digits) => value.toLocaleString('uk', { maximumFractionDigits: digits });
const length = (value) => `${number(value * 100, 1)} см`;

const distance = (check, value) => check.pixels ? `${number(value, 1)} пкс` : length(value);

export function measured(check) {
  if (check.kind === 'hit') return `кадр ${check.value}`;
  if (check.kind === 'force') return `${number(check.value * 100, 0)}%`;
  return check.kind === 'turn' ? `${number(check.value, 0)}°` : distance(check, check.value);
}

export function wanted(check) {
  if (check.kind === 'hit') return `кадр ${check.limit}`;
  if (check.kind === 'force') return `до ${number(check.limit * 100, 0)}%`;
  return `до ${check.kind === 'turn' ? `${number(check.limit, 0)}°` : distance(check, check.limit)}`;
}

/** A body part or a row. A character may have parts of its own, and those keep their names. */
export const part = (name) => ROWS[name] ?? PARTS[name] ?? name;

/** 1 кліп, 2 кліпи, 5 кліпів. */
export function count(n, one, few, many) {
  const tens = n % 100;
  const ones = n % 10;
  const word = tens > 10 && tens < 20 ? many : ones === 1 ? one : ones > 1 && ones < 5 ? few : many;
  return `${n} ${word}`;
}

export function ago(milliseconds) {
  const minutes = Math.floor(milliseconds / 60000);
  if (minutes < 1) return 'щойно';
  if (minutes < 60) return `${minutes} хв тому`;
  const hours = Math.floor(minutes / 60);
  return hours < 24 ? `${hours} год тому` : `${count(Math.floor(hours / 24), 'день', 'дні', 'днів')} тому`;
}

/** What a version is, for the list. */
export function about(version) {
  if (version.by === 'person') {
    const { note } = version;
    return note.startsWith('#') ? `Варіант ${note.slice(1)}` : note.startsWith('<') ? `Перенесено з «${note.slice(1)}»` : `Повернуто ${note}`;
  }
  return version.note || 'Без пояснення';
}
