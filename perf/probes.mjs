// Places in the app's source whose run leaves a `pubky:probe <name>` mark in attribution runs, through conditional
// breakpoints that never pause: the app carries no marks of its own for these steps. `at` is the first occurrence of
// that text in `file` (the breakpoint goes where `§` is, else at its start); `expr` is added to the mark.
export const PROBES = [
  // A read as the app asks it, and the local index's answer to it.
  { name: 'ask', file: 'src/core/services/nexus/nexus.utils.ts', at: 'const sources = ReadSourceService.sources();', expr: 'params.url' },
  { name: 'local first answer', file: 'src/core/services/nexus/nexus.utils.ts', at: 'const unproven = response.status === 404', expr: 'url' },
  { name: 'local hints', file: 'src/core/services/nexus/nexus.utils.ts', at: 'await Promise.allSettled(hints.map(', expr: 'url' },
  { name: 'local page wait', file: 'src/core/services/nexus/nexus.utils.ts', at: 'const outcomes = await within(', expr: 'request.url' },
  { name: 'local answer', file: 'src/core/services/nexus/nexus.utils.ts', at: "if (response.status === 200) return { kind: 'answer'", expr: 'url' },
  // The index: a request waiting for the first view, the view builds, the saved files.
  { name: 'index request', file: 'src/libs/indexer/social/socialIndexer.ts', at: 'await readyPromise;\n      if (!started)', expr: 'request.url' },
  { name: 'index admitted', file: 'src/libs/indexer/social/socialIndexer.ts', at: 'const complete = viewSettled && isComplete(runtime.status());', expr: 'request.url' },
  { name: 'build start', file: 'src/libs/indexer/social/socialIndexer.ts', at: 'const members = forSeed === null ?' },
  { name: 'build members read', file: 'src/libs/indexer/social/socialIndexer.ts', at: 'const hops = new Map<string, number>(members);' },
  { name: 'build snapshot read', file: 'src/libs/indexer/social/socialIndexer.ts', at: 'const input: BuildInput = { snapshot' },
  { name: 'build derived', file: 'src/libs/indexer/social/socialIndexer.ts', at: 'const clocks = new Map<string, readonly TimeSample[]>();' },
  { name: 'build combined', file: 'src/libs/indexer/social/socialIndexer.ts', at: 'if (generation !== run) continue;' },
  { name: 'decode', file: 'src/libs/indexer/savedIndex.ts', at: 'model = await decodeIndexFile(sealer', expr: 'path' },
  { name: 'decoded', file: 'src/libs/indexer/savedIndex.ts', at: "if (model.seed !== seed || !expected(model)) return 'bad';", expr: 'path' },
  { name: 'saved hot applied', file: 'src/libs/indexer/runtime.saved.ts', at: 'const outcome = await saved.load(onRead);\n      §if (run !== mine) return null;' },
  { name: 'saved stage applied', file: 'src/libs/indexer/runtime.saved.ts', at: 'const outcome = await stage();\n      §if (run !== mine) return;' },
];
