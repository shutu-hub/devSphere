import net from 'node:net';
import { randomBytes } from 'node:crypto';

export function requestFixtureJetStream(port, password, subject, payload = {}, user = 'setup') {
  return new Promise((resolve, reject) => {
    const socket = net.createConnection({ host: '127.0.0.1', port });
    const inbox = '_INBOX.chat_fixture.' + randomBytes(12).toString('hex');
    const request = JSON.stringify(payload);
    let buffer = Buffer.alloc(0);
    let sent = false;

    function finish(error, body) {
      socket.destroy();
      if (error) reject(error);
      else resolve(body);
    }

    socket.setTimeout(5000, () => finish(new Error('Fixture JetStream request timed out')));
    socket.on('error', () => finish(new Error('Fixture JetStream connection failed')));
    socket.on('data', data => {
      buffer = Buffer.concat([buffer, data]);
      if (buffer.length > 1024 * 1024) {
        finish(new Error('Fixture JetStream response too large'));
        return;
      }
      let lineEnd;
      while ((lineEnd = buffer.indexOf('\r\n')) >= 0) {
        const line = buffer.subarray(0, lineEnd).toString('utf8');
        const payloadStart = lineEnd + 2;
        if (line.startsWith('MSG ')) {
          const fields = line.split(' ');
          const size = Number(fields.at(-1));
          if (fields[1] !== inbox || !Number.isInteger(size) || size < 0) {
            finish(new Error('Unexpected JetStream response frame'));
            return;
          }
          if (buffer.length < payloadStart + size + 2) return;
          try {
            const result = JSON.parse(buffer.subarray(payloadStart, payloadStart + size).toString('utf8'));
            finish(null, result);
          } catch {
            finish(new Error('Malformed JetStream response'));
          }
          return;
        }

        buffer = buffer.subarray(payloadStart);
        if (!sent && line.startsWith('INFO ')) {
          sent = true;
          const connect = JSON.stringify({ user, pass: password, verbose: false });
          socket.write('CONNECT ' + connect + '\r\nSUB ' + inbox + ' 1\r\nPUB ' + subject + ' '
            + inbox + ' ' + Buffer.byteLength(request) + '\r\n' + request + '\r\n');
        } else if (line === 'PING') {
          socket.write('PONG\r\n');
        } else if (line.startsWith('-ERR')) {
          finish(new Error('The fixture NATS capability rejected the request'));
          return;
        }
      }
    });
  });
}
