import assert from 'node:assert/strict';
import test from 'node:test';
import { isTrustedCaptureRequest, isTrustedDisplayRequest, isTrustedSpeakerRequest, parseRtcAuthorization, rtcAuthorizationTarget, rtcGrantAllows, rtcOriginsFromEnv } from '../electron/rtc-policy.mjs';

test('RTC allows only explicitly configured WSS root addresses and current narrow grants', () => {
  const origins = rtcOriginsFromEnv('wss://rtc.example:4433');
  const now = Date.parse('2026-12-20T00:00:00Z');
  const grant = { url: 'wss://rtc.example:4433/', token: 'header.payload.signature', expires_at: new Date(now + 30000).toISOString(), room_generation: 2 };
  assert.deepEqual(parseRtcAuthorization(grant, origins, now), grant);
  for (const url of ['ws://rtc.example:4433/', 'wss://different.example/', 'wss://rtc.example:4433/?token=x', 'wss://user@rtc.example:4433/']) {
    assert.equal(parseRtcAuthorization({ ...grant, url }, origins, now), null);
  }
  assert.equal(parseRtcAuthorization({ ...grant, expires_at: new Date(now).toISOString() }, origins, now), null);
  assert.equal(parseRtcAuthorization({ ...grant, room_generation: 0 }, origins, now), null);
  assert.equal(parseRtcAuthorization({ ...grant, expires_at: new Date(now + 3600000).toISOString() }, origins, now), null);
  assert.throws(() => rtcOriginsFromEnv('wss://rtc.example/unsafe'));
  assert.throws(() => rtcAuthorizationTarget('43?other=44'));
  assert.equal(rtcAuthorizationTarget('43').path, '/v1/calls/43/media-authorization');
});

test('RTC media permission only accepts the individually requested source in the exact packaged main frame', () => {
  const trusted = 'file:///C:/app/dist/index.html';
  const details = { isMainFrame: true, requestingUrl: `${trusted}#/chat` };
  assert.equal(isTrustedCaptureRequest('media', details, trusted, ['audio'], 'audio'), true);
  assert.equal(isTrustedCaptureRequest('media', details, trusted, ['video'], 'video'), true);
  for (const [permission, request, kinds] of [
    ['display-capture', details, ['audio']], ['media', details, ['audio', 'video']], ['media', details, ['video']],
    ['media', { ...details, isMainFrame: false }, ['audio']], ['media', { ...details, requestingUrl: 'https://host.test/' }, ['audio']],
  ]) assert.equal(isTrustedCaptureRequest(permission, request, trusted, kinds, 'audio'), false);
});

test('only the actual media grant supplies capture source capability', () => {
  const token = `header.${Buffer.from(JSON.stringify({ video: { canPublishSources: ['microphone'] } })).toString('base64url')}.signature`;
  assert.equal(rtcGrantAllows(token, 'microphone'), true);
  assert.equal(rtcGrantAllows(token, 'camera'), false);
  assert.equal(rtcGrantAllows('invalid', 'camera'), false);
});

test('display capture requires a current trusted frame, a gesture, and video on its own', () => {
  const trusted = 'file:///C:/app/dist/index.html';
  const request = { frame: { url: `${trusted}#/chat` }, userGesture: true, audioRequested: false, videoRequested: true };
  assert.equal(isTrustedDisplayRequest(request, trusted), true);
  for (const inconsistent of [
    { userGesture: false }, { audioRequested: true }, { videoRequested: false }, { frame: null }, { frame: { url: 'https://host.test/' } },
  ]) assert.equal(isTrustedDisplayRequest({ ...request, ...inconsistent }, trusted), false);
});

test('speaker selection checks subscription authority and the trusted packaged main frame', () => {
  const trusted = 'file:///C:/app/dist/index.html';
  assert.equal(isTrustedSpeakerRequest({ isMainFrame: true, requestingUrl: `${trusted}#/chat` }, trusted), true);
  assert.equal(isTrustedSpeakerRequest({ isMainFrame: false, requestingUrl: trusted }, trusted), false);
  assert.equal(isTrustedSpeakerRequest({ isMainFrame: true, requestingUrl: 'https://host.test/' }, trusted), false);
  const grant = canSubscribe => `header.${Buffer.from(JSON.stringify({ video: { canSubscribe } })).toString('base64url')}.signature`;
  assert.equal(rtcGrantAllows(grant(true), 'speaker'), true);
  assert.equal(rtcGrantAllows(grant(false), 'speaker'), false);
  assert.equal(rtcGrantAllows(grant(true), 'microphone'), false);
});
