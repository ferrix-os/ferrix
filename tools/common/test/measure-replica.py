#!/usr/bin/env python3
"""Measure a dedicated QEMU forward only. No configurable remote destination."""
import argparse
import concurrent.futures
import http.client
import json
import math
from pathlib import Path
import socket
import ssl
import threading
import time

NAME = 'live.ferrix-os.org'
LOCAL = ('127.0.0.1', 18453)
CLOCK = time.perf_counter
WORKERS = 4


class Guest(http.client.HTTPSConnection):
    def connect(self):
        raw = socket.create_connection(LOCAL, timeout=2)
        try:
            # Match HTTPConnection.connect even with the loopback override.
            raw.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            self.sock = self._context.wrap_socket(raw, server_hostname=NAME)
        except Exception:
            raw.close()
            raise


def client():
    if not hasattr(local, 'guest'):
        local.guest = Guest(NAME, context=context, timeout=2)
    return local.guest


def metrics():
    # Samples can be farther apart than the guest keep-alive timeout.
    c = Guest(NAME, context=context, timeout=2)
    c.request('GET', '/metrics.json')
    r = c.getresponse()
    m = json.loads(r.read())
    c.close()
    if r.status != 200 or m['success']+m['failure'] != m['replies']:
        raise ValueError('inconsistent counters')
    for s in m['services'].values():
        if s['rssKiB'] > s['peakKiB'] or s['uptimeMs'] > m['kernelMs']:
            raise ValueError('invalid process sample')
    return m


def probe(index, start, rate):
    target = start + index / rate
    time.sleep(max(0, target - CLOCK()))
    c = client()
    # Deterministic negative control. Never send this workload to public DNS.
    expected = 404 if index % 20 == 19 else 200
    path = '/intentional-miss' if expected == 404 else '/health.txt'
    sent = CLOCK()
    status, correct = 0, False
    try:
        c.request('GET', path)
        r = c.getresponse()
        data = r.read()
        status = r.status
        correct = status == expected and (status != 200 or data == b'Ferrgate on Ferrix\n')
    except (OSError, http.client.HTTPException):
        c.close()
    end = CLOCK()
    return dict(status=status, expected=expected, correct=correct, start=sent-start,
                end=end-start, latencyMs=1000*(end-sent), scheduleLagMs=1000*(sent-target))


def pct(values, p):
    if not values:
        return None
    return round(sorted(values)[math.ceil(len(values)*p/100)-1], 3)


def summary(rows, elapsed):
    delays = [r['latencyMs'] for r in rows if r['status']]
    ok = sum(200 <= r['status'] < 400 for r in rows)
    return dict(attempts=len(rows),seconds=round(elapsed,3),
                requestsPerSec=round(len(rows)/elapsed,2),
                successPerSec=round(ok/elapsed,2),
                failurePerSec=round((len(rows)-ok)/elapsed,2),
                expected404=sum(r['expected']==404 for r in rows),
                received404=sum(r['status']==404 for r in rows),
                transportErrors=sum(not r['status'] for r in rows),
                unexpected=sum(not r['correct'] for r in rows),
                externalMs={str(p):pct(delays,p) for p in (50,95,99,99.9)},
                scheduleLagP99Ms=pct([r['scheduleLagMs'] for r in rows],99))


def phase(pool, rate, duration):
    start=CLOCK()
    work=[pool.submit(probe,i,start,rate) for i in range(rate*duration)]
    rows=[job.result() for job in work]
    time.sleep(max(0,start+duration-CLOCK()))
    result=summary(rows,CLOCK()-start)
    result['offeredPerSec']=rate
    snapshot=CLOCK()
    result['guest']=metrics()
    result['snapshotDelayMs']=round((CLOCK()-snapshot)*1000,3)
    result['rows']=rows
    return result


def recovery(baseline, rows):
    # First two consecutive 1 s windows meeting the predeclared baseline SLO.
    # Require correct responses and sufficiently many completions in each.
    if baseline['externalMs']['95'] is None:
        return dict(boundMs=None,confirmedBySeconds=None,firstWindowStartSeconds=None)
    bound=max(10.0,2*baseline['externalMs']['95'])
    streak=0
    for i in range(10):
        window=[r for r in rows if i<=r['end']<i+1]
        ok=(len(window)>=8 and all(r['correct'] for r in window)
            and pct([r['latencyMs'] for r in window],95)<=bound)
        streak=streak+1 if ok else 0
        if streak==2:
            return dict(boundMs=bound,confirmedBySeconds=i+1,firstWindowStartSeconds=i-1)
    return dict(boundMs=bound,confirmedBySeconds=None,firstWindowStartSeconds=None)


if __name__=='__main__':
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument('test_certificate',type=Path)
    cli.add_argument('result',type=Path)
    args=cli.parse_args()
    context=ssl.create_default_context(cafile=str(args.test_certificate))
    context.minimum_version=ssl.TLSVersion.TLSv1_3
    context.set_alpn_protocols(['http/1.1'])
    local=threading.local()
    run={'target':'QEMU loopback, 1 vCPU, 512 MiB, TLS 1.3, HTTP/1.1',
         'before':metrics()}
    with concurrent.futures.ThreadPoolExecutor(WORKERS) as pool:
        phase(pool,8,2)
        run['baseline']=phase(pool,10,6)
        run['demand']=phase(pool,75,16)
        run['normal']=phase(pool,10,10)
    run['recovery']=recovery(run['baseline'],run['normal']['rows'])
    run['after']=metrics()
    args.result.write_text(json.dumps(run,indent=2)+'\n')
    for name in ['baseline','demand','normal']:
        print(name,{k:v for k,v in run[name].items() if k not in ('guest','rows')})
    print('recovery',run['recovery'])
    print('after',run['after'])
