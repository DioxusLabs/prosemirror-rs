/**
 * Seeded random edits, applied with the real prosemirror packages.
 *
 * The same edits run against two schemas that differ only in their node and group names, so that
 * code depending on conventional names such as `inline` shows up as a difference.
 *
 * Set RANDOM_EDITS_PER_OP to generate a larger set for a one-off deep comparison.
 */

import { Schema } from 'prosemirror-model';
import { Transform, canJoin, canSplit } from 'prosemirror-transform';

const PER_OP = Number(process.env.RANDOM_EDITS_PER_OP || 40);
const OPS = [
  'replace', 'delete', 'replaceRange', 'deleteRange', 'split',
  'canSplit', 'canJoin', 'addMark', 'removeMark',
];
const TEXTS = ['ab', 'hello', 'é😀', 'x y'];

function spec(names) {
  const { inline, blockquote, image, hardBreak } = names;
  return {
    nodes: {
      doc: { content: 'block+' },
      paragraph: { content: `${inline}*`, group: 'block' },
      [blockquote]: { content: 'block+', group: 'block', defining: true },
      heading: { attrs: { level: { default: 1 } }, content: `${inline}*`, group: 'block', defining: true },
      code_block: { content: 'text*', marks: '', group: 'block', code: true, defining: true },
      horizontal_rule: { group: 'block' },
      bullet_list: { content: 'list_item+', group: 'block' },
      list_item: { content: 'paragraph block*', defining: true },
      text: { group: inline },
      [image]: { inline: true, attrs: { src: { default: 'x' } }, group: inline },
      [hardBreak]: { inline: true, group: inline },
    },
    marks: {
      em: {},
      strong: {},
      link: { attrs: { href: { default: '' } }, inclusive: false },
      code: {},
    },
  };
}

const SCHEMAS = {
  conventional: { inline: 'inline', blockquote: 'blockquote', image: 'image', hardBreak: 'hard_break' },
  renamed: { inline: 'phrasing', blockquote: 'quote', image: 'emoji', hardBreak: 'br' },
};

function createRandom(seed) {
  let state = seed;
  return (n) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return Math.floor((state / 2 ** 32) * n);
  };
}

function createDocGenerator(schema, names, random) {
  const { nodes, marks } = schema;
  const times = (n, f) => Array.from({ length: n }, f);
  const inline = () =>
    times(random(4), () => {
      const kind = random(8);
      if (kind === 0) return nodes[names.image].create();
      if (kind === 1) return nodes[names.hardBreak].create();
      const mark = random(3) === 0 ? [marks[['em', 'strong', 'code'][random(3)]].create()] : [];
      return schema.text(TEXTS[random(TEXTS.length)], mark);
    });
  const paragraph = () => nodes.paragraph.create(null, inline());
  const block = (depth) => {
    const kind = random(depth > 2 ? 4 : 7);
    if (kind < 2) return paragraph();
    if (kind === 2) return nodes.heading.create({ level: 1 + random(3) }, inline());
    if (kind === 3) {
      if (random(3) === 0) return nodes.horizontal_rule.create();
      return nodes.code_block.create(null, random(3) ? schema.text('code') : null);
    }
    if (kind === 4) return nodes[names.blockquote].create(null, blocks(depth + 1));
    return nodes.bullet_list.create(
      null,
      times(1 + random(3), () =>
        nodes.list_item.create(null, [paragraph(), ...(random(3) ? [] : [block(depth + 1)])])
      )
    );
  };
  const blocks = (depth) => times(1 + random(3), () => block(depth));
  return () => nodes.doc.create(null, blocks(0));
}

function applyOp(op, doc, from, to, slice, em) {
  if (op === 'canSplit') return canSplit(doc, from);
  if (op === 'canJoin') return canJoin(doc, from);
  const tr = new Transform(doc);
  if (op === 'replace') tr.replace(from, to, slice);
  else if (op === 'delete') tr.delete(from, to);
  else if (op === 'replaceRange') tr.replaceRange(from, to, slice);
  else if (op === 'deleteRange') tr.deleteRange(from, to);
  else if (op === 'addMark') tr.addMark(from, to, em);
  else if (op === 'removeMark') tr.removeMark(from, to, em);
  else {
    if (!canSplit(doc, from)) return null;
    tr.split(from);
  }
  return { doc: tr.doc.toJSON(), steps: tr.steps.map((step) => step.toJSON()) };
}

/** Whether a position falls between the two UTF-16 units of one character. */
function isInsideCharacter(doc, pos) {
  const { nodeBefore, nodeAfter, textOffset } = doc.resolve(pos);
  return textOffset > 0 && !(nodeBefore.text.isWellFormed() && nodeAfter.text.isWellFormed());
}

export function randomEdits() {
  return Object.entries(SCHEMAS).map(([name, names]) => {
    const schemaSpec = spec(names);
    const schema = new Schema(schemaSpec);
    const random = createRandom(12345);
    const randomDoc = createDocGenerator(schema, names, random);
    const range = (size) => [random(size + 1), random(size + 1)].sort((a, b) => a - b);
    const em = schema.marks.em.create();
    const cases = [];
    for (const op of OPS) {
      for (let count = 0; count < PER_OP; ) {
        const doc = randomDoc();
        const source = randomDoc();
        const [from, to] = range(doc.content.size);
        const slice = source.slice(...range(source.content.size));
        // Rust strings cannot represent half of a surrogate pair.
        if (/\\ud[89a-f]/.test(JSON.stringify(slice.content))) continue;
        const insideCharacter = isInsideCharacter(doc, from) || isInsideCharacter(doc, to);
        let expected;
        try {
          expected = applyOp(op, doc, from, to, slice, em);
        } catch {
          continue;
        }
        if (expected === null) continue;
        count++;
        cases.push({
          op, from, to, doc: doc.toJSON(),
          ...(op.startsWith('replace') && {
            slice: {
              content: slice.content.toJSON() || [],
              openStart: slice.openStart,
              openEnd: slice.openEnd,
            },
          }),
          ...(insideCharacter ? { insideCharacter } : { expected }),
        });
      }
    }
    return { name, spec: schemaSpec, cases };
  });
}
