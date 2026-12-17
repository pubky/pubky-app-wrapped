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
  { name: 'nexus answer', file: 'src/core/services/nexus/nexus.utils.ts', at: 'if (startedAt !== undefined) {', expr: 'url' },
  // Home's default reach: Network once the viewer's counts say they follow enough people.
  { name: 'home reach check', file: 'src/hooks/useDefaultHomeReach/useDefaultHomeReach.ts', at: 'return canLoadCounts && (isLocalReadPending || qualifies);', expr: 'isLoading' },
  { name: 'home reach network', file: 'src/hooks/useDefaultHomeReach/useDefaultHomeReach.ts', at: 'applyDefaultReach(REACH.NETWORK);' },
  // The sign-in's bootstrap answer, read and then stored.
  { name: 'bootstrap answer', file: 'src/core/application/bootstrap/bootstrap.ts', at: 'NexusBootstrapService.fetch(pubky),\n      params.lastRead,\n      params.allowedTypes,\n    ]);\n    §if (params.isCurrent' },
  { name: 'bootstrap stored', file: 'src/core/application/bootstrap/bootstrap.ts', at: '// After the posts: the new-posts head shows only posts whose details are stored.\n    §await' },
  // Its steps: the 0.x file details, then notifications, users (with the viewer's counts) and posts side by side, then
  // the new-posts head of the All stream.
  { name: 'bootstrap files fetched', file: 'src/core/application/bootstrap/bootstrap.ts', at: 'const [{ unread, nextPollCursor }] = await Promise.all([' },
  { name: 'notifications persisted', file: 'src/core/application/notification/notification.ts', at: '    return { unread, nextPollCursor };' },
  { name: 'users persisted', file: 'src/core/services/local/stream/users/users.ts', at: 'return userIds;', expr: 'userIds.length' },
  { name: 'posts tx asked', file: 'src/core/services/local/stream/posts/posts.ts', at: 'const detailIds = postDetails.map((d) => d.id);' },
  { name: 'posts tx entered', file: 'src/core/services/local/stream/posts/posts.ts', at: 'const existingDetails = await PostDetailsModel.findByIdsPreserveOrder(detailIds);' },
  { name: 'posts tx read', file: 'src/core/services/local/stream/posts/posts.ts', at: 'const protectedCountIds = new Set(detailIds.filter' },
  { name: 'posts tx writes', file: 'src/core/services/local/stream/posts/posts.ts', at: 'PostDetailsModel.bulkSave(liveDetails),' },
  { name: 'posts persisted', file: 'src/core/services/local/stream/posts/posts.ts', at: '    if (Object.keys(postReplies).length > 0) {', expr: 'detailIds.length' },
  { name: 'bootstrap kept newer', file: 'src/core/application/bootstrap/bootstrap.ts', at: 'return { unread, nextPollCursor, lastRead };' },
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
  { name: 'apply plan', file: 'src/libs/indexer/savedIndex.apply.ts', at: 'const planned = await plansOf(models, homeservers, checks);' },
  { name: 'apply batch', file: 'src/libs/indexer/savedIndex.apply.ts', at: 'const { batch, kept, leaves, skipped, change } = await batchOf(models, planned);' },
  { name: 'apply commit', file: 'src/libs/indexer/savedIndex.apply.ts', at: 'committed = await store.commit(batch);' },
  { name: 'apply committed', file: 'src/libs/indexer/savedIndex.apply.ts', at: 'if (committed.stale) continue;' },
  { name: 'saved hot applied', file: 'src/libs/indexer/runtime.saved.ts', at: 'const outcome = await saved.load(onRead);\n      §if (run !== mine) return null;' },
  { name: 'saved stage applied', file: 'src/libs/indexer/runtime.saved.ts', at: 'const outcome = await stage();\n      §if (run !== mine) return;' },
];
