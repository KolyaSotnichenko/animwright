// Everything the window says about engine names.
import { count, lang, t } from './language.js';
import { creature } from './uk.js';

export const PARTS = {
  hips: t('Hips'), spine: t('Lower back'), chest: t('Chest'), head: t('Head'), weapon: t('Weapon'),
  body: t('Body'), root: t('Whole figure'), leg_r: t('Right leg'), leg_l: t('Left leg'), thigh_r: t('Right thigh'), thigh_l: t('Left thigh'), shin_r: t('Right shin'), shin_l: t('Left shin'),
  upper_arm_r: t('Right shoulder'), lower_arm_r: t('Right elbow'), hand_r: t('Right hand'),
  upper_arm_l: t('Left shoulder'), lower_arm_l: t('Left elbow'), hand_l: t('Left hand'),
  upper_leg_r: t('Right thigh'), lower_leg_r: t('Right knee'), foot_r: t('Right foot'), toes_r: t('Right toes'),
  upper_leg_l: t('Left thigh'), lower_leg_l: t('Left knee'), foot_l: t('Left foot'), toes_l: t('Left toes'),
};

export const ROWS = { arm_r: t('Right arm'), weapon: t('Weapon'), arm_l: t('Left arm'), foot_r: t('Right foot'), foot_l: t('Left foot'),
  hand_r: t('Right hand'), hand_l: t('Left hand'), fingers_r: t('Right fingers'), fingers_l: t('Left fingers'), face: t('Face'), cloth: t('Cloth'), shapes: t('Shapes') };

/** A joint of a body is a place, and is not called like the part that hangs from it. */
export const JOINTS = {
  hips: t('Hips'), chest: t('Chest'), head: t('Head'),
  upper_arm_r: t('Right shoulder'), lower_arm_r: t('Right elbow'), hand_r: t('Right wrist'),
  upper_arm_l: t('Left shoulder'), lower_arm_l: t('Left elbow'), hand_l: t('Left wrist'),
  upper_leg_r: t('Right hip'), lower_leg_r: t('Right knee'), foot_r: t('Right ankle'), toes_r: t('Right toes'),
  upper_leg_l: t('Left hip'), lower_leg_l: t('Left knee'), foot_l: t('Left ankle'), toes_l: t('Left toes'),
};

// Creatures are built in many ways, so their parts are named by the engine: leg_front_l, wing_r_2, tail.
const GROUPS = {
  body: 'body', spine: 'spine', neck: 'neck', head: 'head', tail: 'tail', jaw: 'jaw', leg: 'leg', wing: 'wing', fin: 'fin', arm: 'arm',
  ear: 'ear', horn: 'horn', antenna: 'antenna', fang: 'fang', abdomen: 'abdomen', torso: 'belly',
};
const ENDS = { front: 'front', back: 'back', l: 'left', r: 'right' };

export const CHECKS = {
  hit: [t('Hit'), t('The frame in which the weapon or the striking body part moves fastest. One frame of difference is allowed.'), 'hit'],
  force: [t('Strength of the hit'), t('Speed of the fastest other move of the same part, in percent of the hit. If it is almost the same, the hit is weak.'), 'power'],
  slide: [t('Foot sliding'), t('How far a foot moves while it stands on the ground.'), 'foot'],
  ground: [t('Below the floor'), t('How deep the body or the weapon sinks under the floor.'), 'floor'],
  turn: [t('Jerks'), t('The largest turn of a bone within one frame.'), 'jerk'],
  reach: [t('Step within reach'), t('How far the target of a foot is beyond what the leg can reach.'), 'reach'],
  limit: [t('Limits of motion'), t('How far a part of the object goes beyond its limits: in degrees for turning, in metres for sliding.'), 'limit'],
  fingers: [t('Fingers'), t('How far a finger bends, in percent of what a hand allows.'), 'fingers'],
  face: [t('Face'), t('How far the eyes turn and the face is pulled, in percent of what looks natural.'), 'face'],
  cloth: [t('Cloth'), t('How deep the body comes through the cloth and how far it stretches, in percent of what is allowed.'), 'cloth'],
  pieces: [t('Clothes'), t('Whether the body comes through what lies over it and whether that comes apart or is crushed, at its worst: how deep or how far in centimetres, or how much is left of a crushed piece.'), 'cloth'],
  through: [t('Through a part'), t('How deep one part of the object goes into another.'), 'through'],
};

const number = (value, digits) => value.toLocaleString(lang, { maximumFractionDigits: digits });
const length = (value) => t('{n} cm', { n: number(value * 100, 1) });

const distance = (check, value) => check.pixels ? t('{n} px', { n: number(value, 1) }) : length(value);

/** Checks that join several measures, so that only the share of the limit means something. */
const SHARES = ['fingers', 'face', 'cloth'];

/** A share of what is left of a crushed piece, or a length. */
const amount = (damage, value) => damage.harm === 'crushed' ? t('{n}% left', { n: number(value, 0) }) : length(value);

const HARMS = { through: t('the body comes through it'), lifted: t('it stands off the body'), apart: t('it comes apart'), crushed: t('it is crushed') };

/** What is wrong with a piece over the body, in words. */
export function harmed(check) {
  const { damage } = check;
  return t('{piece} at {where}: {harm}, {places}, {worst} at worst.', { piece: tidy(damage.piece), where: part(damage.at).toLowerCase(), harm: HARMS[damage.harm], places: count(damage.places, 'place|places'), worst: amount(damage, damage.measure) });
}

/** The frame to show for a check. */
export const worstFrame = (check) => check.damage?.frame ?? check.from;

/** `short` leaves out the word before a number that has an icon. */
export function measured(check, short = false) {
  if (check.kind === 'hit') return short ? `${check.value}` : t('frame {from}', { from: check.value });
  if (check.kind === 'force') return `${number(check.value * 100, 0)}%`;
  if (check.kind === 'pieces') return check.damage ? amount(check.damage, check.damage.measure) : length(0);
  if (SHARES.includes(check.kind)) return `${number((check.value / check.limit) * 100, 0)}%`;
  if (check.kind === 'limit') return number(check.value, 2);
  return check.kind === 'turn' ? `${number(check.value, 0)}°` : distance(check, check.value);
}

export function wanted(check) {
  if (check.kind === 'hit') return t('frame {from}', { from: check.limit });
  if (check.kind === 'force') return t('up to {most}', { most: `${number(check.limit * 100, 0)}%` });
  if (SHARES.includes(check.kind)) return t('up to {most}', { most: '100%' });
  if (check.kind === 'pieces') {
    if (!check.damage) return t('nothing wrong');
    return check.damage.harm === 'crushed' ? t('at least {least}', { least: amount(check.damage, check.damage.allowed) }) : t('up to {most}', { most: length(check.damage.allowed) });
  }
  if (check.kind === 'limit') return t('up to {most}', { most: number(check.limit, 2) });
  return t('up to {most}', { most: check.kind === 'turn' ? `${number(check.limit, 0)}°` : distance(check, check.limit) });
}

/** A name made of words, for people: `tail_tip` is "Tail tip". */
const tidy = (name) => {
  const words = name.replaceAll('_', ' ').trim();
  return words ? words[0].toUpperCase() + words.slice(1) : name;
};

/** A cloth, a lock of hair or a part by the name that the character gives it: `sleeve_l` is "Sleeve, left". */
export function named(name) {
  const [, rest, side] = name.match(/^(.+?)(?:_([lr]))?$/) ?? [null, name];
  return side ? t(side === 'l' ? '{name}, left' : '{name}, right', { name: tidy(rest) }) : tidy(rest);
}

/** A body part or a row. A character may have parts of its own, and those are called as it names them. */
export function part(name, flat = false) {
  // A drawn hand is one part and has no fingers to bend.
  const known = (flat ? PARTS[name] : null) ?? ROWS[name] ?? PARTS[name];
  if (known) return known;
  const [first, ...rest] = name.split('_');
  // cape_8_1 is a bone of a cloth, also when the character no longer has a cloth of that name.
  if (!GROUPS[first]) return named(name.replace(/_\d+_\d+$/, ''));
  return lang === 'uk' ? creature(first, rest) : english(first, rest);
}

/** leg_front_l_2 is "Front left leg 2". */
function english(first, rest) {
  const words = [...rest.filter((end) => ENDS[end]).map((end) => ENDS[end]), GROUPS[first], ...rest.filter((end) => !ENDS[end])].join(' ');
  return words[0].toUpperCase() + words.slice(1);
}

export function ago(milliseconds) {
  const minutes = Math.floor(milliseconds / 60000);
  if (minutes < 1) return t('just now');
  if (minutes < 60) return t('{n} min ago', { n: minutes });
  const hours = Math.floor(minutes / 60);
  return hours < 24 ? t('{n} h ago', { n: hours }) : t('{days} ago', { days: count(Math.floor(hours / 24), 'day|days') });
}

/** What a version is, for the list. */
export function about(version) {
  if (version.by === 'person') {
    const { note } = version;
    return note.startsWith('#') ? t('Variant {n}', { n: note.slice(1) }) : note.startsWith('<') ? t('Brought over from “{name}”', { name: note.slice(1) }) : t('Brought back {version}', { version: note });
  }
  return version.note || t('No explanation');
}

/** Parts of a creature by what they do. */
export const LIMBS = { leg: t('stands on the ground'), chain: t('bends'), wing: t('flaps') };
