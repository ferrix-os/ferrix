"""Oracle NAT ingress for Starling only. Preserve the guest's loopback sandbox."""
import asyncio
import socket
import time

LISTEN = ("10.0.0.135", 64738)
TARGET = ("127.0.0.1", 64738)
streams = set()
flows = {}


async def pump(reader, writer):
    while data := await asyncio.wait_for(reader.read(16384), 300):
        writer.write(data)
        await writer.drain()


async def client(reader, writer):
    if len(streams) >= 64:
        writer.close()
        return
    streams.add(writer)
    upstream = None
    tasks = set()
    try:
        peer, upstream = await asyncio.wait_for(asyncio.open_connection(*TARGET), 5)
        tasks = {asyncio.create_task(pump(reader, upstream)),
                 asyncio.create_task(pump(peer, writer))}
        await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
    except (OSError, asyncio.TimeoutError):
        pass
    finally:
        streams.discard(writer)
        writer.close()
        if upstream:
            upstream.close()
        for task in tasks:
            task.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)


class Voice(asyncio.DatagramProtocol):
    def connection_made(self, transport):
        self.transport = transport
        self.loop = asyncio.get_running_loop()
        self.expire()

    def expire(self):
        for addr, (sock, last) in list(flows.items()):
            if time.monotonic() - last > 60:
                self.loop.remove_reader(sock)
                sock.close()
                del flows[addr]
        self.loop.call_later(5, self.expire)

    def reply(self, sock, addr):
        try:
            data = sock.recv(4097)
            if 0 < len(data) <= 4096:
                self.transport.sendto(data, addr)
        except OSError:
            pass

    def datagram_received(self, data, addr):
        if not 0 < len(data) <= 4096:
            return
        if addr in flows:
            sock = flows[addr][0]
        elif len(flows) < 256:
            sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            sock.setblocking(False)
            sock.connect(TARGET)
            self.loop.add_reader(sock, self.reply, sock, addr)
        else:
            return
        flows[addr] = sock, time.monotonic()
        try:
            sock.send(data)
        except OSError:
            pass


async def main():
    await asyncio.get_running_loop().create_datagram_endpoint(Voice, local_addr=LISTEN)
    async with await asyncio.start_server(client, *LISTEN) as server:
        await server.serve_forever()


asyncio.run(main())
