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

// Creatures are built in many ways, so their parts are named by the engine: leg_front_l, wing_r_2, tail.
const GROUPS = {
  body: ['Тулуб', 0], spine: ['Спина', 1], neck: ['Шия', 1], head: ['Голова', 1], tail: ['Хвіст', 0], jaw: ['Щелепа', 1],
  leg: ['Лапа', 1], wing: ['Крило', 2], fin: ['Плавець', 0], arm: ['Рука', 1], ear: ['Вухо', 2], horn: ['Ріг', 0],
  antenna: ['Вусик', 0], fang: ['Ікло', 2], abdomen: ['Черевце', 2], torso: ['Живіт', 0],
};
const ENDS = { front: ['передній', 'передня', 'переднє'], back: ['задній', 'задня', 'заднє'], l: ['лівий', 'ліва', 'ліве'], r: ['правий', 'права', 'праве'] };

export const CHECKS = {
  hit: ['Влучання', 'Кадр, на якому зброя чи частина тіла, що б’є, рухається найшвидше. Допускається різниця в один кадр.', 'hit'],
  force: ['Сила удару', 'Швидкість найшвидшого іншого руху тієї ж частини, у відсотках від удару. Якщо вона майже така сама, удар слабкий.', 'power'],
  slide: ['Ковзання стоп', 'Наскільки стопа зсувається, поки стоїть на землі.', 'foot'],
  ground: ['Нижче підлоги', 'Наскільки тіло чи зброя провалюється під підлогу.', 'floor'],
  turn: ['Ривки', 'Найбільший поворот кістки за один кадр.', 'jerk'],
  reach: ['Крок у межах ноги', 'Наскільки ціль стопи далі, ніж дістає нога.', 'reach'],
  limit: ['Межі руху', 'Наскільки деталь предмета виходить за межі, задані для неї: у градусах для повороту, у метрах для зсуву.', 'limit'],
  through: ['Крізь деталь', 'Наскільки глибоко одна деталь предмета заходить в іншу.', 'through'],
};

const number = (value, digits) => value.toLocaleString('uk', { maximumFractionDigits: digits });
const length = (value) => `${number(value * 100, 1)} см`;

const distance = (check, value) => check.pixels ? `${number(value, 1)} пкс` : length(value);

export function measured(check) {
  if (check.kind === 'hit') return `кадр ${check.value}`;
  if (check.kind === 'force') return `${number(check.value * 100, 0)}%`;
  if (check.kind === 'limit') return number(check.value, 2);
  return check.kind === 'turn' ? `${number(check.value, 0)}°` : distance(check, check.value);
}

export function wanted(check) {
  if (check.kind === 'hit') return `кадр ${check.limit}`;
  if (check.kind === 'force') return `до ${number(check.limit * 100, 0)}%`;
  if (check.kind === 'limit') return `до ${number(check.limit, 2)}`;
  return `до ${check.kind === 'turn' ? `${number(check.limit, 0)}°` : distance(check, check.limit)}`;
}

/** A body part or a row. A character may have parts of its own, and those keep their names. */
export function part(name) {
  const known = ROWS[name] ?? PARTS[name];
  if (known) return known;
  const [first, ...rest] = name.split('_');
  if (!GROUPS[first]) return name;
  const [word, gender] = GROUPS[first];
  return [word, ...rest.map((end) => ENDS[end]?.[gender] ?? end)].join(' ');
}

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

/** Parts of a creature by what they do. */
export const LIMBS = { leg: 'стоїть на землі', chain: 'гнеться', wing: 'махає' };
