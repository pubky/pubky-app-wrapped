// Places in the app's source whose run leaves a `pubky:probe <name>` mark in attribution runs, through conditional
// breakpoints that never pause: the app carries no marks of its own for these steps. `at` is the first occurrence of
// that text in `file` (the breakpoint goes where `§` is, else at its start); `expr` is added to the mark, its minified name found
// through `bind` where the map has no names (sourcemap.mjs).

// The indexer package's compiled files, the source its maps hold in the app's bundle.
export const INDEXER = 'node_modules/@synonymdev/pubky-indexer/dist/';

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
  // The sign-in's bootstrap answer, read and then stored; whether it carries the viewer, and says it is indexed.
  { name: 'bootstrap answer', file: 'src/core/application/bootstrap/bootstrap.ts', at: 'NexusBootstrapService.fetch(pubky),\n      params.lastRead,\n      params.allowedTypes,\n    ]);\n    §if (params.isCurrent', js: "$bootstrapData.users.length + ' users, viewer ' + $bootstrapData.users.some((u) => u.details && u.details.id === $pubky) + ', indexed ' + $bootstrapData.indexed" },
  // Each read the local index answered, and how.
  { name: 'local answer kind', file: 'src/core/services/nexus/nexus.utils.ts', at: '// The index answers in Nexus\'s response shape.\n  §if (local.kind', js: "$local.kind + ($local.kind === 'not_found' ? ' known=' + $local.known : '') + ($local.kind === 'answer' && $params.url.endsWith('/counts') ? ' following=' + $local.json.following : '') + ' ' + $params.url" },
  // Counts an index change moved, read again: the user and following before and after.
  { name: 'kept counts read', file: 'src/core/services/indexer/indexer.ts', at: 'const after = response.json as NexusUserCounts;\n      §if (response.status', js: "$user.slice(0, 8) + ' following ' + $before.following + ' -> ' + $after.following" },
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
  // Home's page hydration: the posts' answer, their 0.x files, the posts stored, their authors stored.
  { name: 'hydrate answered', file: 'src/core/application/stream/posts/post.ts', at: 'await FileApplication.fetchFilesForPosts(postBatch);', expr: 'cacheMissPostIds.length' },
  { name: 'hydrate files done', file: 'src/core/application/stream/posts/post.ts', at: 'await LocalStreamPostsService.persistPosts({', expr: 'cacheMissPostIds.length' },
  { name: 'hydrate posts stored', file: 'src/core/application/stream/posts/post.ts', at: 'await this.fetchMissingPostAuthors({ posts: postBatch, viewerId, isCurrent });', expr: 'cacheMissPostIds.length' },
  { name: 'hydrate done', file: 'src/core/application/stream/posts/post.ts', at: 'const repostedUris = postBatch', expr: 'cacheMissPostIds.length' },
  // A feed's loads: started, its cached row prepared, a page asked and answered.
  { name: 'feed load', file: 'src/hooks/useStreamPagination/useStreamPagination.ts', at: 'if (!quiet) setLoadingState(isInitialLoad, true);', expr: 'streamId' },
  { name: 'feed prepared', file: 'src/hooks/useStreamPagination/useStreamPagination.ts', at: 'const cachedLastPostTimestamp = await StreamPostsController.getCachedLastPostTimestamp({ streamId });', expr: 'streamId' },
  { name: 'feed page asked', file: 'src/hooks/useStreamPagination/useStreamPagination.ts', at: 'const committedRemovalsAtRequest = committedRemovalsRef.current;', expr: 'streamId' },
  { name: 'feed page answered', file: 'src/hooks/useStreamPagination/useStreamPagination.ts', at: '// every write below belongs to state that no longer exists.\n          §if (isStale()) return;', expr: 'streamId' },
  { name: 'page read', file: 'src/core/controllers/stream/posts/posts.ts', at: 'const slice = await PostStreamApplication.getOrFetchStreamSlice({', expr: 'streamId' },
  // Every app error as it is made, with what caused it.
  { name: 'app error', file: 'src/libs/error/error.factories.ts', at: 'const error = new AppError({', js: "$message + ' | ' + ($params.cause ? $params.cause.name + ': ' + String($params.cause.message).slice(0, 80) + ' | ' + String($params.cause.stack).split('\\n').slice(1, 30).join(' ') : '') + ' | at ' + ((Error.stackTraceLimit = 40), new Error().stack).split('\\n').slice(2, 30).join(' ')", max: 6000 },
  // The app's database connection closed and reopened after a failed operation, with that failure.
  { name: 'db recovery', file: 'src/core/database/franky/franky.recovery.ts', at: 'recovery = { connection, reopened: reopen(database, state), callers: 0 };', js: "$error ? $error.name + ': ' + $error.message : '?'", bind: { error: 'catch\\((\\w+)\\)' } },
  // What a mounted card waits on: a local read that missed and fetches, and the shared live reads' batches.
  { name: 'card fetch', file: 'src/hooks/useLocalFirstQuery/useLocalFirstQuery.ts', at: 'const users = usersNamedBy(key);', expr: 'key' },
  { name: 'live batch opened', file: 'src/hooks/useLocalFirstQuery/sharedLiveReads.ts', at: 'const opened: Batch = {' },
  // A batch kept from delivering by reads still pending: how many, and the first of their keys.
  { name: 'live waiting', file: 'src/hooks/useLocalFirstQuery/sharedLiveReads.ts', at: 'if (batch.open || batch.reading.size > 0) return;', js: "$batch.open || $batch.reading.size === 0 ? 'none' : $batch.reading.size + ' ' + [...$queries].filter(([, q]) => $batch.reading.has(q)).slice(0, 3).map(([k]) => k).join(' ')" },
  // Each run of a shared live read, by its key: the Dexie reads the page makes.
  { name: 'live read', file: 'src/hooks/useLocalFirstQuery/sharedLiveReads.ts', at: 'const batch = startRead(started);', js: "([...$queries].find(([, q]) => q === $started) ?? ['?'])[0]", max: 160 },
  // Each render of a feed card's body, and whether its post is known yet.
  { name: 'card render', file: 'src/components/organisms/Timeline/Posts/FeedItem/TimelineFeedItem.tsx', at: 'const timelineFeed = useTimelineFeedContext();', js: "$postId.slice(-13) + ' ' + ($postDetails === undefined ? 'pending' : $postDetails === null ? 'missing' : 'known')" },
  { name: 'live delivered', file: 'src/hooks/useLocalFirstQuery/sharedLiveReads.ts', at: 'for (const query of changed) query.value = query.next;', expr: 'changed.length' },
  // The index, as the app bundles the package's compiled files: a request waiting for the first view, the view
  // builds, the saved files.
  { name: 'index request', file: `${INDEXER}social/socialIndexer.js`, at: 'await readyPromise;', expr: 'request.url', bind: 'async request\\((\\w+)\\)' },
  { name: 'index admitted', file: `${INDEXER}social/socialIndexer.js`, at: 'const complete = viewSettled && isComplete(runtime.status());', expr: 'request.url', bind: 'async request\\((\\w+)\\)' },
  { name: 'build start', file: `${INDEXER}social/socialIndexer.js`, at: 'const members = forSeed === null ?' },
  { name: 'build members read', file: `${INDEXER}social/socialIndexer.js`, at: 'const hops = new Map(members);' },
  { name: 'build snapshot read', file: `${INDEXER}social/socialIndexer.js`, at: 'const input = { snapshot' },
  { name: 'build derived', file: `${INDEXER}social/socialIndexer.js`, at: 'const clocks = new Map();' },
  { name: 'build combined', file: `${INDEXER}social/socialIndexer.js`, at: '// Started again meanwhile: its own rebuild follows.\n                §if (generation !== run)' },
  { name: 'decode', file: `${INDEXER}savedIndex.js`, at: 'model = await decodeIndexFile(await sealer.open(bytes, path)' },
  { name: 'decoded', file: `${INDEXER}savedIndex.js`, at: 'if (model.seed !== seed || !expected(model))' },
  { name: 'apply plan', file: `${INDEXER}savedIndex.apply.js`, at: 'const planned = await plansOf(models, homeservers, checks);' },
  { name: 'apply batch', file: `${INDEXER}savedIndex.apply.js`, at: 'const { batch, kept, leaves, skipped, change } = await batchOf(models, planned);' },
  { name: 'apply commit', file: `${INDEXER}savedIndex.apply.js`, at: 'committed = await store.commit(batch);' },
  { name: 'apply committed', file: `${INDEXER}savedIndex.apply.js`, at: 'if (committed.stale)\n                continue;' },
  { name: 'saved hot applied', file: `${INDEXER}runtime.saved.js`, at: 'const outcome = await saved.load(onRead);\n            §if (run !== mine)' },
  { name: 'saved stage applied', file: `${INDEXER}runtime.saved.js`, at: 'const outcome = await stage();\n            §if (run !== mine)' },
];
