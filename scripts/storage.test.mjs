import assert from 'node:assert/strict'
import test from 'node:test'
import { matchesName, readConnectionLibrary, storeConnectionLibrary } from '../src/profiles.ts'
import { persistWorkspace, restoreSavedWorkspace } from '../src/workspace-storage.ts'

function useStorage(t) {
  const entries = new Map()
  const original = Object.getOwnPropertyDescriptor(globalThis, 'localStorage')
  Object.defineProperty(globalThis, 'localStorage', {
    configurable: true,
    value: {
      getItem: (key) => entries.get(key) ?? null,
      setItem: (key, value) => entries.set(key, value),
    },
  })
  t.after(() => {
    if (original) Object.defineProperty(globalThis, 'localStorage', original)
    else delete globalThis.localStorage
  })
}

test('migrates a legacy profile, strips credentials and round-trips connection groups', (t) => {
  useStorage(t)
  localStorage.setItem('tablebee.connection', JSON.stringify({
    host: 'db.test', user: 'fixture', port: 3306, password: 'legacy-test-password',
  }))
  const library = readConnectionLibrary()
  assert.equal(library.profiles.length, 1)
  const [profile] = library.profiles
  assert.equal(profile.name, 'db.test')
  assert.equal(profile.engine, 'mysql')
  assert.equal(profile.tls, true)
  assert.equal(profile.environment, 'local')
  assert.equal(Object.hasOwn(profile, 'password'), false)

  profile.groupId = 'backends'
  library.groups.push({ id: 'backends', name: 'Backends', collapsed: true })
  storeConnectionLibrary(library)
  assert.deepEqual(readConnectionLibrary(), library)
  assert.equal(localStorage.getItem('tablebee.profiles').includes('legacy-test-password'), false)
})

test('preserves the SingleStore engine and TLS CA in a saved profile', (t) => {
  useStorage(t)
  localStorage.setItem('tablebee.profiles', JSON.stringify({
    groups: [],
    profiles: [{
      id: 'singlestore', engine: 'singlestore', name: 'Analytics',
      host: 'cluster.example.test', port: 3306, user: 'analyst', database: 'reporting',
      tls: true, tlsCa: '/certificates/singlestore_bundle.pem',
    }],
  }))
  const library = readConnectionLibrary()
  storeConnectionLibrary(library)
  const [profile] = readConnectionLibrary().profiles
  assert.equal(profile.engine, 'singlestore')
  assert.equal(profile.tlsCa, '/certificates/singlestore_bundle.pem')
  assert.deepEqual(readConnectionLibrary(), library)
})

test('finds objects by a case-insensitive name or initials', () => {
  assert.equal(matchesName('ApiService_v2', ' asv '), true)
  assert.equal(matchesName('api_service-v2', 'SERVICE'), true)
  assert.equal(matchesName('ApiService_v2', 'sv3'), false)
})

test('restores SQL, table and routine tabs per profile and bounds saved workspaces', (t) => {
  useStorage(t)
  const workspace = {
    tabs: [
      { kind: 'sql', sql: 'SELECT 1' },
      { kind: 'table', table: { schema: 'atelier', name: 'produits' } },
      { kind: 'routine', routine: { schema: 'atelier', name: 'refresh', kind: 'PROCEDURE' } },
    ],
    selected: 2,
    schema: 'atelier',
  }
  for (let index = 0; index < 21; index++) persistWorkspace(`profile-${index}`, workspace)
  assert.equal(restoreSavedWorkspace('profile-0'), undefined)
  assert.deepEqual(restoreSavedWorkspace('profile-1'), workspace)
  assert.deepEqual(restoreSavedWorkspace('profile-20'), workspace)
  persistWorkspace('bad', { ...workspace, tabs: [{ kind: 'routine', routine: { name: 'broken' } }] })
  assert.equal(restoreSavedWorkspace('bad'), undefined)
})
