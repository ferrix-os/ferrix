#!/usr/bin/env python3
"""Verify one quote against an independently provisioned AK and PCR policy."""
import argparse
import hashlib
import json
from pathlib import Path
import secrets
import subprocess
import tempfile
import time


def check(ok):
    if not ok:
        raise ValueError('attestation policy mismatch')


def binding(nonce, manifest):
    return hashlib.sha256(b'Ferrix quote v1\0'+nonce+hashlib.sha256(manifest.read_bytes()).digest()).digest()


def verify(args):
    with args.state.open('r') as f:
        # Only one verifier consumes the challenge, even across competing requests.
        args.state.unlink()
        state=json.load(f)
    age=time.monotonic()-state['time']
    check(0<=age<=90)
    nonce=bytes.fromhex(state['nonce'])
    check(len(nonce)==32)
    challenge=binding(nonce,args.manifest)
    check(challenge.hex()==state['binding'])
    # Policy and AK must come from the verifier, never from the attester.
    policy=json.loads(args.policy.read_text())
    check(policy['manifest_sha256']==hashlib.sha256(args.manifest.read_bytes()).hexdigest())
    check(hashlib.sha256(args.ak.read_bytes()).hexdigest()==policy['ak_sha256'])
    values=[bytes.fromhex(policy['sha256'][str(i)]) for i in [4,7,9]]
    check(all(len(x)==32 and any(x) for x in values))
    check(args.quote.stat().st_size<=4096 and args.signature.stat().st_size<=2048)
    q=args.quote.read_bytes()
    check(q[:6]==bytes.fromhex('ff5443478018'))
    offset=8+int.from_bytes(q[6:8],'big')
    check(q[offset:offset+34]==b'\x00\x20'+challenge)
    # TPMS_CLOCK_INFO + firmwareVersion, exactly one SHA256 bank and PCRs 4,7,9.
    offset+=34+17+8
    check(q[offset:]==bytes.fromhex('00000001000b039002000020')+hashlib.sha256(b''.join(values)).digest())
    with tempfile.TemporaryDirectory() as tmp:
        path=Path(tmp)/'expected.pcr'
        path.write_bytes(b''.join(values))
        subprocess.run(['tpm2_checkquote','-u',args.ak,'-m',args.quote,'-s',args.signature,
                        '-f',path,'-l','sha256:4,7,9','-g','sha256','-q',challenge.hex()],
                       stdout=subprocess.DEVNULL,check=True,timeout=10)
    print(json.dumps({'quote':'matched enrolled policy','hardware_origin':'requires independent enrollment',
                      'manifest_sha256':policy['manifest_sha256']}))


if __name__=='__main__':
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument('manifest',type=Path)
    cli.add_argument('state',type=Path)
    actions=cli.add_subparsers(dest='operation',required=True)
    actions.add_parser('challenge')
    v=actions.add_parser('verify')
    for opt in ('policy','ak','quote','signature'):
        v.add_argument('--'+opt,type=Path,required=True)
    args=cli.parse_args()
    try:
        if args.operation=='challenge':
            nonce=secrets.token_bytes(32)
            msg=binding(nonce,args.manifest).hex()
            with args.state.open('x') as out:
                json.dump({'time':time.monotonic(),'nonce':nonce.hex(),'binding':msg},out)
            print(msg)
        else:
            verify(args)
    except (ValueError, KeyError, OSError, subprocess.SubprocessError) as error:
        cli.exit(1,'REFUSED: '+str(error)+'\n')
