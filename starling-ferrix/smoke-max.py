"""Use disposable guests only on the local, ephemeral Max test VM."""
import math
import os
from pathlib import Path
import ssl
import struct
import subprocess
import tempfile
import time

from pymumble_py3 import Mumble


def wait(condition):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if condition():
            return
        time.sleep(0.05)
    raise TimeoutError('no matching Mumble event')


# The disposable server generates its own cert on first boot. Do not send
# credentials. Require the same certificate for both local guest sessions.
pins = set()


class LocalSocket(ssl.SSLSocket):
    def connect(self, addr):
        if addr[:2] != ('127.0.0.1', 64739):
            raise ValueError('only the Max loopback forward is allowed')
        super().connect(addr)
        pins.add(self.getpeercert(binary_form=True))
        if len(pins) != 1:
            self.close()
            raise ValueError('guest certificate changed')


def desktop_test(script, bob, texts):
    with tempfile.TemporaryDirectory() as tmp:
        cert = Path(tmp) / 'lab.pem'
        cert.write_text(ssl.DER_cert_to_PEM_cert(next(iter(pins))))
        env = dict(os.environ, SSL_CERT_FILE=str(cert))
        desktop = subprocess.Popen(['xvfb-run', '-a', 'bash', script], env=env)
        try:
            wait(lambda: any(u['name'] == 'Desktop' for u in bob.users.values()))
            actor = next(k for k, u in bob.users.items() if u['name'] == 'Desktop')
            bob.channels[0].send_text_message('Hello desktop from Max')
            wait(lambda: (actor, 'Hello Bob from Mumble') in texts)
            print('Mumble desktop joined and replied OK')
        finally:
            if desktop.wait(timeout=20):
                raise RuntimeError('desktop harness failed')


def local_tls(sock, **kwargs):
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    ctx.check_hostname = False
    ctx.verify_mode = ssl.CERT_NONE
    ctx.sslsocket_class = LocalSocket
    return ctx.wrap_socket(sock, server_hostname='localhost')


def run():
    if not __debug__:
        raise RuntimeError('run without -O')
    ssl.wrap_socket = local_tls
    alice, bob = [Mumble('127.0.0.1', name, port=64739, reconnect=False)
                  for name in ('Alice', 'Bob')]
    texts, sounds = [], []
    bob.callbacks.set_callback('text_received', lambda m: texts.append((m.actor, m.message)))
    bob.callbacks.set_callback('sound_received', lambda u, s: sounds.append((u['name'], s.pcm)))
    bob.set_receive_sound(True)
    alice.start()
    try:
        wait(lambda: len(alice.users) == 1)
        actor = next(iter(alice.users))
        bob.start()
        wait(lambda: len(alice.users) == len(bob.users) == 2)
        print('Two guests synchronized', alice.control_socket.version())
        alice.channels[0].send_text_message('Hello from Max')
        wait(lambda: (actor, 'Hello from Max') in texts)
        print('Channel text OK')
        pcm = b''.join(struct.pack('<h', int(10000 * math.sin(2 * math.pi * 440 * i / 48000)))
                       for i in range(24000))
        alice.sound_output.add_sound(pcm)
        wait(lambda: len(sounds) >= 3)
        assert all(name == 'Alice' for name, _ in sounds)
        assert max(abs(v[0]) for _, data in sounds for v in struct.iter_unpack('<h', data)) > 1000
        print('Tunneled Opus decoded', len(sounds), 'frames')
        alice.stop()
        wait(lambda: len(bob.users) == 1)
        print('Disconnect OK')
        if script := os.environ.get('STARLING_DESKTOP_TEST'):
            desktop_test(script, bob, texts)
    finally:
        if alice.is_alive():
            alice.stop()
        if bob.is_alive():
            bob.stop()


if __name__ == '__main__':
    run()
