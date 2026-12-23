import assert from 'node:assert/strict';
import { X509Certificate } from 'node:crypto';
import { lstat, mkdtemp, readFile, realpath, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, dirname, join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';

const prefix = 'syncwave-r0-turn-profile-';
const supportedVersions = new Set(['159.0.8154.60', '159.0.8154.112']);
const turnHostname = 'turn.syncwave.test';

function lengthDelimited(field, bytes) {
  assert.ok(bytes.length < 128);
  return Buffer.concat([Buffer.from([(field << 3) | 2, bytes.length]), bytes]);
}

function trustSettings() {
  // Chromium 159 server_certificate_database.proto: trust_type=TRUSTED (3), with a DNS name constraint.
  const trust = lengthDelimited(1, Buffer.from([0x08, 0x03]));
  const constraints = lengthDelimited(2, lengthDelimited(1, Buffer.from(turnHostname)));
  return Buffer.concat([trust, constraints]);
}

async function seedTrust(profile, certificate) {
  const path = join(profile, 'Default', 'ServerCertificate');
  assert.ok((await lstat(path)).isFile(), 'Chromium did not initialize the certificate database');
  const database = new DatabaseSync(path);
  try {
    assert.deepEqual(database.prepare('PRAGMA table_info(certificates)').all().map(column => column.name),
      ['sha256hash_hex', 'der_cert', 'trust_settings']);
    const version = database.prepare("SELECT value FROM meta WHERE key = 'version'").get();
    assert.equal(Number(version?.value), 1);
    assert.equal(database.prepare('SELECT count(*) AS count FROM certificates').get().count, 0);
    const added = database.prepare('INSERT INTO certificates (sha256hash_hex, der_cert, trust_settings) VALUES (?, ?, ?)')
      .run(certificate.fingerprint256.replaceAll(':', '').toLowerCase(), certificate.raw, trustSettings());
    assert.equal(added.changes, 1);
  } finally {
    database.close();
  }
}

export async function launchWithTurnFixtureTrust(chromium, options, endpoint, rootFile) {
  assert.equal(endpoint.hostname, turnHostname);
  const certificate = new X509Certificate(await readFile(rootFile));
  assert.ok(certificate.ca && certificate.checkIssued(certificate) && certificate.verify(certificate.publicKey));
  assert.ok(Date.parse(certificate.validTo) > Date.now());
  const parent = await realpath(tmpdir());
  const profile = await mkdtemp(join(parent, prefix));
  let context;
  const dispose = async () => {
    try {
      await context?.close();
    } finally {
      const path = await realpath(profile);
      assert.ok(dirname(path) === parent && basename(path).startsWith(prefix));
      await rm(path, { recursive: true, maxRetries: 4, retryDelay: 100 });
      await assert.rejects(lstat(path), { code: 'ENOENT' });
      console.error('chromium_fixture_profile_removed=true');
    }
  };
  try {
    context = await chromium.launchPersistentContext(profile, options);
    const probe = context.pages()[0] ?? await context.newPage();
    const cdp = await context.newCDPSession(probe);
    const response = await cdp.send('Browser.getVersion');
    const version = response.product.split('/').at(-1);
    assert.ok(supportedVersions.has(version), `profile fixture requires a pinned Chromium version, observed ${version}`);
    let error;
    try {
      await probe.goto(endpoint.href, { timeout: 5000 });
    } catch (failure) {
      error = failure.message.match(/net::ERR_[A-Z_]+/)?.[0];
    }
    assert.equal(error, 'net::ERR_CERT_AUTHORITY_INVALID', 'blank profile must reject the TURN leaf');
    await context.close();
    context = undefined;
    await seedTrust(profile, certificate);
    context = await chromium.launchPersistentContext(profile, options);
    await Promise.all(context.pages().map(page => page.goto('about:blank')));
    return { browser: context, version, dispose, evidence: {
      scope: 'temporary-chromium-profile', hostname: turnHostname,
      rootSha256: certificate.fingerprint256.replaceAll(':', ''), rejectedBeforeTrust: error,
    } };
  } catch (error) {
    await dispose();
    throw error;
  }
}
