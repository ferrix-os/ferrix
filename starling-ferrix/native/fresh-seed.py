"""Offline initial database generator for Starling b5921315. No lab disk needed."""
from pathlib import Path
import hashlib, os, re, sqlite3, struct, sys, time

SCHEMA=Path(__file__).with_name('userdata-schema.sql')
MIGRATIONS=('0001_account','0002_account_device','0001_account_record')
def verifier(password, salt):
    if not re.fullmatch(b'[0-9a-f]{48}', password) or len(salt)!=16:
        raise ValueError('Expected random 192-bit password encoded in hex and 128-bit salt')
    rounds=210000
    return salt+struct.pack('>I',rounds)+hashlib.pbkdf2_hmac('sha256',password,salt,rounds,32)

def database(secret):
    if len(secret)!=52 or secret[16:20]!=struct.pack('>I',210000):
        raise ValueError('Invalid native password verifier')
    now=time.time_ns()//1000000
    with sqlite3.connect(':memory:') as db:
        db.executescript(SCHEMA.read_text(encoding='ascii'))
        db.executemany('INSERT INTO starling_migration VALUES (?,?)',[(name,now) for name in MIGRATIONS])
        db.execute("INSERT INTO account VALUES (1,0,'SuperUser','',X'',?,NULL,X'',X'',?,?)",(secret,now,now))
        db.commit()
        return db.serialize()

if __name__=='__main__':
    os.umask(0o077)
    password=sys.stdin.buffer.readline(52).rstrip(b'\r\n')
    payload=database(verifier(password,os.urandom(16)))
    if password in payload:raise RuntimeError('Unexpected plaintext')
    with Path(sys.argv[1]).open('xb') as f:f.write(payload)
