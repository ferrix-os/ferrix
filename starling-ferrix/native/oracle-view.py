"""Private dashboard viewer. Run with python -I oracle-view.py. Stops after 30 minutes idle."""
from pathlib import Path
import hashlib, http.client, http.server, socket, ssl, subprocess, time, sys
from urllib.parse import urlsplit
home=Path.home()/'.ssh'
host='live.ferrix-os.org'
cert=Path(__file__).with_name('oracle-public.pem').read_bytes().replace(b'\r\n',b'\n')
if hashlib.sha256(cert).hexdigest()!='89529231b38ab1be63b600eb9b01b96a7c80ebb769cbb5e19ecfaa65ecf169bc':raise ValueError('certificate mismatch')
tls=ssl.create_default_context(cadata=cert.decode())
tls.set_alpn_protocols(['http/1.1'])
def fetch(path):
    name=('nginx.' if path=='/counter' else '')+host
    with socket.create_connection(('127.0.0.1',45954),timeout=7) as sock:
        with tls.wrap_socket(sock,server_hostname=name) as s:
            uri='/' if path=='/counter' else path
            s.sendall(f'GET {uri} HTTP/1.1\r\nHost: {name}\r\nConnection: close\r\n\r\n'.encode())
            r=http.client.HTTPResponse(s)
            r.begin()
            if r.status!=200:raise ValueError(r.status)
            data=r.read(1048576)
            if path=='/':
                data=data.replace(b'https://nginx.live.ferrix-os.org/',b'/counter').replace(b'nginx.live.ferrix-os.org',b'private Oracle guest')
            return data
routes={'/':'text/html; charset=utf-8','/counter':'application/json','/metrics.json':'application/json','/status.js':'application/javascript','/style.css':'text/css','/status.css':'text/css','/assets/logo-mark.svg':'image/svg+xml','/assets/favicon.svg':'image/svg+xml'}
class Viewer(http.server.BaseHTTPRequestHandler):
    def log_message(self,*args):pass
    def do_GET(self):
        path=urlsplit(self.path).path
        if self.headers.get('Host')!='127.0.0.1:45953' or path not in routes or self.headers.get('Sec-Fetch-Site')=='cross-site':
            self.send_error(404);return
        try:data=fetch(path)
        except Exception as e:
            print(type(e).__name__,str(e)[:100],flush=True);self.send_error(502);return
        self.server.last=time.monotonic()
        self.send_response(200)
        self.send_header('Cache-Control','no-store')
        self.send_header('Content-Type',routes[path])
        self.send_header('Content-Length',str(len(data)))
        self.send_header('Content-Security-Policy',"default-src 'self'; frame-ancestors 'none'; base-uri 'none'")
        self.end_headers()
        self.wfile.write(data)
with http.server.ThreadingHTTPServer(('127.0.0.1',45953),Viewer) as server:
    p=subprocess.Popen(['ssh.exe','-N','-o','BatchMode=yes','-o','ExitOnForwardFailure=yes','-o','ServerAliveInterval=30','-o','IdentitiesOnly=yes','-o','StrictHostKeyChecking=yes','-o','UserKnownHostsFile='+str(home/'ferrix-oci-known-hosts'),'-i',str(home/'ferrix-oci'),'-L','127.0.0.1:45954:127.0.0.1:39454','opc@92.6.24.78'],stdin=subprocess.DEVNULL)
    try:
        for i in range(50):
            if p.poll() is not None:raise RuntimeError('SSH failed')
            try:page=fetch('/');break
            except ConnectionRefusedError:time.sleep(.2)
        else:raise TimeoutError()
        if b'Live host' not in page:raise RuntimeError('wrong dashboard')
        print('http://127.0.0.1:45953/',flush=True)
        server.last=time.monotonic()
        server.timeout=3
        while p.poll() is None and time.monotonic()-server.last<1800:server.handle_request()
    finally:
        p.terminate();p.wait()
