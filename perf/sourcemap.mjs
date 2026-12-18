// The export's source maps, kept beside the served site (never served): places probes by original source and names the
// frames of a CPU profile by the file and function they came from.
import fs from 'node:fs';
import path from 'node:path';

const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
const DIGIT = new Int8Array(128).fill(-1);
for (let i = 0; i < B64.length; i++) DIGIT[B64.charCodeAt(i)] = i;

/** Segments per generated line: [genCol] or [genCol, source, origLine, origCol, name?], all 0-based. */
export function decodeMappings(mappings) {
  const lines = [[]];
  let genCol = 0;
  let src = 0;
  let line = 0;
  let col = 0;
  let name = 0;
  const fields = [];
  let i = 0;
  while (i < mappings.length) {
    const c = mappings.charCodeAt(i);
    if (c === 59) {
      lines.push([]);
      genCol = 0;
      i++;
      continue;
    }
    if (c === 44) {
      i++;
      continue;
    }
    fields.length = 0;
    while (i < mappings.length) {
      const ch = mappings.charCodeAt(i);
      if (ch === 44 || ch === 59) break;
      let value = 0;
      let shift = 0;
      let more;
      do {
        const d = DIGIT[mappings.charCodeAt(i++)];
        more = d & 32;
        value += (d & 31) * 2 ** shift;
        shift += 5;
      } while (more);
      fields.push(value % 2 ? -Math.floor(value / 2) : value / 2);
    }
    genCol += fields[0];
    const seg = [genCol];
    if (fields.length >= 4) {
      src += fields[1];
      line += fields[2];
      col += fields[3];
      seg.push(src, line, col);
      if (fields.length >= 5) {
        name += fields[4];
        seg.push(name);
      }
    }
    lines.at(-1).push(seg);
  }
  return lines;
}

/** The app's own path of a webpack source (`webpack://_N_E/./src/x.ts` is `src/x.ts`). */
const cleanSource = (s) => s.replace(/^webpack:\/\/[^/]*\//, '').replace(/^\.\//, '').replace(/\?.*$/, '');

/** Every map under `mapsDir` by the served path of its script (`/_next/static/chunks/x.js`), the script in `appDir`. */
export function loadMaps(mapsDir, appDir) {
  const maps = new Map();
  if (!mapsDir || !fs.existsSync(mapsDir)) return maps;
  const walk = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) walk(p);
      else if (e.name.endsWith('.js.map')) {
        const rel = '/' + path.relative(mapsDir, p).split(path.sep).join('/').replace(/\.map$/, '');
        maps.set(rel, { file: p, rel, js: path.join(appDir, rel) });
      }
    }
  };
  walk(mapsDir);
  return maps;
}

/** Parses a map on first use. */
export function open(entry) {
  if (!entry.parsed) {
    const raw = JSON.parse(entry.raw ?? fs.readFileSync(entry.file, 'utf8'));
    const { js } = entry;
    entry.parsed = {
      sources: raw.sources.map(cleanSource),
      contents: raw.sourcesContent ?? [],
      names: raw.names ?? [],
      lines: decodeMappings(raw.mappings),
      code: fs.existsSync(js) ? fs.readFileSync(js, 'utf8').split('\n') : null,
    };
  }
  return entry.parsed;
}

/** The original position of a generated one: { source, line, col, name } (0-based), or null. */
export function originalAt(parsed, genLine, genCol) {
  const segs = parsed.lines[genLine];
  if (!segs || segs.length === 0) return null;
  let lo = 0;
  let hi = segs.length - 1;
  if (segs[0][0] > genCol) return null;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (segs[mid][0] <= genCol) lo = mid;
    else hi = mid - 1;
  }
  const s = segs[lo];
  if (s.length < 4) return null;
  return { source: parsed.sources[s[1]], line: s[2], col: s[3], name: s.length > 4 ? parsed.names[s[4]] : null };
}

/**
 * Generated places of a probe: `{ file, at, expr }` marks `pubky:probe <name>` when the code at the first occurrence of
 * `at` in `file` runs. `expr` is an identifier of that scope, optionally with one property (`params.url`), added to the
 * mark; its minified name is read from the map's names near the probe, else, for a map without names, from `bind`: a
 * regular expression whose last match in the generated code before the probe captures it. `js` instead marks the value
 * of an expression of that scope, `$name` standing for its identifiers, `bind` then naming the expression per name.
 */
export function placeProbe(maps, probe) {
  const places = [];
  for (const entry of maps.values()) {
    entry.raw ??= fs.readFileSync(entry.file, 'utf8');
    if (!entry.raw.includes(probe.file)) continue;
    const p = open(entry);
    const si = p.sources.findIndex((s) => s.endsWith(probe.file));
    if (si < 0 || !p.contents[si]) continue;
    const text = p.contents[si];
    const [pre, post] = probe.at.includes('§') ? probe.at.split('§') : ['', probe.at];
    const found = text.indexOf(pre + post);
    if (found < 0) continue;
    const at = found + pre.length;
    const before = text.slice(0, at).split('\n');
    const oLine = before.length - 1;
    const oCol = before.at(-1).length;
    // The first generated segment at or after the probe's original position on its line, else the last one before it:
    // a package's compiled file is mapped by whole lines.
    let best = null;
    let fallback = null;
    const earlier = (a, gl, s) => gl < a.line || (gl === a.line && s[0] < a.col);
    p.lines.forEach((segs, gl) => {
      for (const s of segs) {
        if (s.length < 4 || s[1] !== si || s[2] !== oLine) continue;
        if (s[3] < oCol) {
          if (!fallback || s[3] > fallback.oc || (s[3] === fallback.oc && earlier(fallback, gl, s))) fallback = { line: gl, col: s[0], oc: s[3] };
        } else if (!best || s[3] < best.oc || (s[3] === best.oc && earlier(best, gl, s))) best = { line: gl, col: s[0], oc: s[3] };
      }
    });
    best ??= fallback;
    if (!best) continue;
    let condition = `performance.mark(${JSON.stringify(`pubky:probe ${probe.name}`)})`;
    if (probe.js) {
      // `$name` stands for that identifier of the probe's scope, by its minified name.
      const value = probe.js.replace(/\$(\w+)/g, (_, ident) => minifiedName(p, si, ident, oLine) ?? boundName(p, best, probe.bind?.[ident]) ?? ident);
      condition = `performance.mark(${JSON.stringify(`pubky:probe ${probe.name} `)} + (() => { try { return String(${value}).slice(0, ${probe.max ?? 400}); } catch { return '?'; } })())`;
    } else if (probe.expr) {
      const [ident, ...props] = probe.expr.split('.');
      const prop = props.join('.');
      const local = minifiedName(p, si, ident, oLine) ?? boundName(p, best, probe.bind) ?? ident;
      const value = prop ? `${local}.${prop}` : local;
      condition = `performance.mark(${JSON.stringify(`pubky:probe ${probe.name} `)} + (typeof ${local} === 'undefined' ? '?' : ${local} == null ? String(${local}) : String(${value}).slice(0, 160)))`;
    }
    places.push({ url: entry.rel, line: best.line, col: best.col, condition: `(${condition}, false)` });
  }
  return places;
}

/** The generated identifier the map names `ident` nearest above `oLine` in source `si`. */
function minifiedName(p, si, ident, oLine) {
  const ni = p.names.indexOf(ident);
  if (ni < 0 || !p.code) return null;
  let best = null;
  p.lines.forEach((segs, gl) => {
    for (const s of segs) {
      if (s.length < 5 || s[4] !== ni || s[1] !== si || s[2] > oLine || oLine - s[2] > 60) continue;
      // Nearest line above; on one line the later column, a parameter after its method's name.
      if (!best || s[2] > best.ol || (s[2] === best.ol && s[3] > best.oc)) best = { ol: s[2], oc: s[3], gl, gc: s[0] };
    }
  });
  if (!best) return null;
  const m = /^[A-Za-z_$][\w$]*/.exec(p.code[best.gl]?.slice(best.gc) ?? '');
  return m ? m[0] : null;
}

/** The local `bind` captures in the generated code before a probe's place. */
function boundName(p, place, bind) {
  if (!bind || !p.code) return null;
  const code = p.code[place.line]?.slice(Math.max(0, place.col - 4000), place.col) ?? '';
  const found = [...code.matchAll(new RegExp(bind, 'g'))].at(-1);
  return found ? found[1] : null;
}
