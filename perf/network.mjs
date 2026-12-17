// The test network the runs read: throwaway users on the local testnet homeserver, written with the libraries the app
// writes with. Keys live in this process only and are never written anywhere.
import { createRequire } from 'node:module';
import { sleep } from './cdp.mjs';

const require = createRequire(import.meta.url);
const { Keypair, Pubky, PublicKey } = require('@synonymdev/pubky');
const { buildFollow, buildPost, buildTag, buildUri, buildUser } = require('pubky-social-specs');

const HOMESERVER = '8pinxxgqs41n4aididenw5apqp1urfmzdztr8jt4abrkdn435ewo';
const ADMIN = 'http://localhost:6288/generate_signup_token';
const NEXUS = 'http://localhost:8080';
const CLIENT_ID = 'perf-seed.local';
const WORDS =
  'pubky local index nexus homeserver post follow tag reply thread feed note people network read write key time sync page card profile light fast slow open data'.split(
    ' ',
  );
const LABELS = ['rust', 'pubky', 'bitcoin', 'music', 'art', 'dev', 'news', 'photo', 'travel', 'food', 'books', 'tea'];

// Deterministic choices, so every run of the workflow writes the same shape.
function rng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

async function pool(items, size, fn) {
  let i = 0;
  await Promise.all(
    Array.from({ length: Math.min(size, items.length) }, async () => {
      while (i < items.length) {
        const item = items[i++];
        await fn(item);
      }
    }),
  );
}

export function createNetwork({ users = 160, follows = 40, rounds = 20, seed = 1 } = {}) {
  const pubky = Pubky.testnet('localhost');
  const rand = rng(seed);
  const pick = (list) => list[Math.floor(rand() * list.length)];
  const text = (n) => Array.from({ length: n }, () => pick(WORDS)).join(' ');
  const people = []; // { id, keypair, session, posts: [uri] }
  const counts = { users: 0, follows: 0, posts: 0, replies: 0, reposts: 0, tags: 0 };
  let viewer = null;

  // One user's writes go one at a time: the homeserver refuses concurrent uploads by one user with a 429.
  const put = async (person, built) => {
    for (let attempt = 0; ; attempt++) {
      try {
        return await person.session.storage.putBytes(built.path, built.body);
      } catch (e) {
        if (e?.data?.statusCode !== 429 || attempt === 5) throw e;
        await sleep(200 * 2 ** attempt);
      }
    }
  };

  async function signUp(name) {
    const token = await (await fetch(ADMIN, { headers: { 'X-Admin-Password': 'admin' } })).text();
    const keypair = Keypair.random();
    await pubky.signer(keypair).signup(PublicKey.from(HOMESERVER), token.trim());
    const session = await pubky.signer(keypair).signin(CLIENT_ID);
    const person = { id: keypair.publicKey.z32(), name, keypair, session, posts: [] };
    await put(person, buildUser(person.id, { name, bio: text(6) }));
    // As the app does after onboarding: tell Nexus about the new user.
    await fetch(`${NEXUS}/v1/ingest/${person.id}`, { method: 'PUT' }).catch(() => null);
    counts.users += 1;
    return person;
  }

  async function writePost(person) {
    const known = people.filter((p) => p.posts.length > 0);
    const r = rand();
    let fields = { kind: 'note', content: text(8 + Math.floor(rand() * 20)), attachments: [] };
    if (r < 0.2 && known.length > 0) {
      fields.parent = pick(pick(known).posts);
      counts.replies += 1;
    } else if (r < 0.28 && known.length > 0) {
      fields = { ...fields, content: '', embed: pick(pick(known).posts) };
      counts.reposts += 1;
    }
    const post = buildPost(person.id, fields);
    await put(person, post);
    person.posts.push(buildUri(person.id, 'post', post.id));
    counts.posts += 1;
    return post;
  }

  return {
    counts,
    get viewer() {
      return viewer;
    },
    /** The viewer follows `follows` people; their own follows reach the rest, a hop or two out. */
    async seed() {
      for (let i = 0; i < users; i++) people.push(null);
      await pool([...people.keys()], 8, async (i) => {
        people[i] = await signUp(i === 0 ? 'Viewer' : `Member ${i}`);
      });
      viewer = people[0];
      const others = people.slice(1);
      const edges = [];
      for (const p of others.slice(0, follows)) edges.push([viewer, p]);
      for (const p of others) {
        const n = others.indexOf(p) < follows ? 15 : 8;
        const seen = new Set([p.id]);
        while (seen.size <= n) {
          const q = rand() < 0.1 ? viewer : pick(others);
          if (seen.has(q.id)) continue;
          seen.add(q.id);
          edges.push([p, q]);
        }
      }
      await pool(people, 8, async (from) => {
        for (const [, to] of edges.filter(([f]) => f === from)) {
          await put(from, buildFollow(from.id, to.id));
          counts.follows += 1;
        }
      });
      // Round by round, so every author's posts spread over the whole seeding time.
      for (let r = 0; r < rounds; r++) {
        await pool(people.filter((p) => p !== viewer || r % 4 === 0), 8, (p) => writePost(p));
      }
      const all = people.flatMap((p) => p.posts);
      await pool(people, 8, async (p) => {
        for (let i = 0; i < 6; i++) {
          await put(p, buildTag(p.id, pick(all), pick(LABELS)));
          counts.tags += 1;
        }
      });
      return { viewer: viewer.id, ...counts };
    },
    /** New posts by people the viewer follows, as between two visits. */
    async churn(n) {
      const followed = people.slice(1, follows + 1);
      for (let i = 0; i < n; i++) await writePost(pick(followed));
    },
    /** Resolves once Nexus serves the newest post of each of the last writers. */
    async nexusCaughtUp(timeoutMs = 600000) {
      const last = people.filter((p) => p.posts.length > 0).map((p) => p.posts.at(-1));
      const end = Date.now() + timeoutMs;
      for (const uri of last) {
        const [, author, id] = uri.match(/^pubky:\/\/([^/]+)\/.*\/([^/]+)$/);
        while ((await fetch(`${NEXUS}/v1/post/${author}/${id}`).catch(() => null))?.status !== 200) {
          if (Date.now() > end) throw new Error(`Nexus has not indexed ${uri}`);
          await sleep(1000);
        }
      }
    },
    /** Stands in for Pubky Ring: approves the app's pubkyauth:// request as the viewer. */
    approve: (authUrl) => pubky.signer(viewer.keypair).approveAuthRequest(authUrl),
    /** Files in the viewer's saved index folder, which another device starts from. */
    savedFiles: () => viewer.session.storage.list('/priv/app.pubky/v1/index/').catch(() => []),
  };
}
