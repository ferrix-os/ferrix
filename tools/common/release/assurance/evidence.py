#!/usr/bin/env python3
"""Build a signed evidence set for the BIOS Ferrgate profile, or verify it offline."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess as sp
import tempfile


def require(test, detail):
    if not test:
        raise ValueError(detail)


def digest(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


def write(path, obj):
    path.write_text(json.dumps(obj, indent=2, sort_keys=True) + '\n')


def command(*args, **kw):
    return sp.check_output(args, **kw).decode().strip()


def build(args):
    out, root = args.directory.resolve(), args.source.resolve()
    disk = root/'build/x86_64/bios-linuxless-web'
    image = disk/'ferrix-bios-linuxless-web.qcow2'
    kernel, initrd = disk/'KERNEL.ELF', disk/'INITRD.IMG'
    cfg = disk/'iso/boot/grub/grub.cfg'
    require(digest(image) == args.expected, 'image changed')
    command('python3', 'tools/common/check/check-boot-line.py', '--arch', 'x86_64',
            '--profile', 'present', '--log', args.log.resolve(), '--kernel', kernel,
            '--no-claim', '--set', 'linux_abi=off', '--set', 'personality=none',
            '--set', 'fs=none', cwd=root)
    lines = [line.strip() for line in args.log.read_text().splitlines()
             if re.match(r'\s*build\s+profile=', line)]
    require(len(lines) == 1, 'ambiguous boot record')
    line = lines[0].split(';')[0].split()[1:]
    settings = dict(pair.split('=', 1) for pair in line)
    require(len(settings) == len(line), 'duplicate boot flags')
    require('multiboot2 /boot/ferrix ferrix.web ferrix.unisolated\n' in cfg.read_text(),
            'unexpected command line')
    # Compare real bytes inside the disk, loader and archive with the staged inputs.
    with tempfile.TemporaryDirectory() as work:
        raw = Path(work)/'disk.raw'
        loader = Path(work)/'loader'
        command('qemu-img', 'convert', '-f', 'qcow2', '-O', 'raw', image, raw)
        command('objcopy', '--strip-debug', disk/'iso/boot/ferrix', loader)
        for name, local in [('ferrix', loader), ('grub/grub.cfg', cfg)]:
            command('grub-fstest', '-r', 'loop0,msdos1', raw, 'cmp', '/boot/'+name, local)
        elf = loader.read_bytes()
        for file in [kernel, initrd]:
            require(elf.count(file.read_bytes()) == 1, 'loader content mismatch')
        with initrd.open('rb') as f:
            names = command('cpio', '--quiet', '-it', stdin=f).splitlines()
        require(names == ['net', 'web', 'signer'], 'unexpected process set')
        services = {}
        for name in names:
            with initrd.open('rb') as f:
                data = sp.check_output(['cpio','--quiet','-i','--to-stdout',name], stdin=f)
            require(data == (disk/'native'/name).read_bytes(), 'service mismatch')
            services[name] = hashlib.sha256(data).hexdigest()
        loader_hash = digest(loader)
    write(out/'services.json', services)
    sources = {}
    for name, sub, repo in [('ferrix','.','ferrix'), ('apps','src/user/apps','apps'),
                            ('website','docs/website','ferrix-os.github.io')]:
        rev = command('git', 'rev-parse','HEAD',cwd=root/sub)
        sources[name] = {'uri':'git+https://github.com/ferrix-os/'+repo+'.git',
                         'digest':{'gitCommit':rev}, 'patchSha256':digest(out/(name+'.patch'))}
    meta = {
        'version':1, 'architecture':'x86_64', 'firmware':'BIOS/GRUB',
        'configuration':settings, 'profile':settings['profile'],
        'mitigations':settings['mitigations']=='on', 'linux_abi':settings['linux_abi']!='off',
        'kernel_memory':settings['kernel_memory'], 'services':names,
        'boot_record_origin':'local KVM replica', 'service_manifest_sha256':digest(out/'services.json'),
        'source_commit':sources['ferrix']['digest']['gitCommit'],'sources':sources,
        'kernel_sha256':digest(kernel), 'initrd_sha256':digest(initrd),
        'multiboot_elf_sha256':loader_hash, 'grub_cfg_sha256':digest(cfg),
        'image_sha256':args.expected, 'claim_level':'experimental, no certification claim',
        'iommu_isolation':False, 'trusted_dma_driver':'net',
        'runtime_attestation':{'status':'unavailable', 'reason':'BIOS deployment has no enrolled attestation key or measured boot policy'},
        'tools':{tool:command(tool,'--version').splitlines()[0] for tool in
                 ['rustc','cargo','grub-mkimage','objcopy','qemu-img','cpio']},
        'public_materials':{name:digest(out/name) for name in
                            ['fullchain.pem','account.txt','spki.der','README.md','boot.txt']},
    }
    write(out/'manifest.json',meta)
    subjects = [{'name':name, 'digest':{'sha256':digest(path)}} for name,path in
                [(image.name,image),('manifest.json',out/'manifest.json'),('services.json',out/'services.json')]]
    deps = [{'uri':s['uri'],'digest':s['digest']} for s in sources.values()]
    write(out/'provenance.json',{
        '_type':'https://in-toto.io/Statement/v1','subject':subjects,
        'predicateType':'https://slsa.dev/provenance/v1',
        'predicate':{'buildDefinition':{
            'buildType':'https://github.com/ferrix-os/ferrix/tree/'+meta['source_commit']+'#bios-web-v1',
            'externalParameters':{'flags':settings,'patches':{n:v['patchSha256'] for n,v in sources.items()}},
            'resolvedDependencies':deps},
            'runDetails':{'builder':{'id':'urn:ferrix:local-builder:ed25519:'+digest(out/'builder.pem')}}}})
    for file in ('manifest.json','provenance.json'):
        command('openssl','pkeyutl','-sign','-rawin','-inkey',args.key,
                '-in',out/file,'-out',out/(file+'.sig'))


def verify(args):
    out=args.directory
    require(digest(out/'builder.pem')==args.pin, 'unexpected publisher')
    for file in ('manifest.json','provenance.json'):
        command('openssl','pkeyutl','-verify','-rawin','-pubin','-inkey',out/'builder.pem',
                '-in',out/file,'-sigfile',out/(file+'.sig'))
    meta=json.loads((out/'manifest.json').read_text())
    prov=json.loads((out/'provenance.json').read_text())
    require(prov['_type']=='https://in-toto.io/Statement/v1' and
            prov['predicateType']=='https://slsa.dev/provenance/v1','wrong statement format')
    subjects={s['name']:s['digest']['sha256'] for s in prov['subject']}
    require(len(prov['subject'])==3 and subjects=={
        'ferrix-bios-linuxless-web.qcow2':meta['image_sha256'],
        'manifest.json':digest(out/'manifest.json'),
        'services.json':digest(out/'services.json')},'inconsistent provenance')
    require(subjects['services.json']==meta['service_manifest_sha256'],'service manifest mismatch')
    for name, sha in meta['public_materials'].items():
        require(Path(name).name==name and digest(out/name)==sha,'changed '+name)
    for name in ['ferrix','apps','website']:
        require(digest(out/(name+'.patch'))==meta['sources'][name]['patchSha256'],'changed source')
    if args.image:
        require(digest(args.image)==meta['image_sha256'],'wrong image')
    print(json.dumps({'publisher_signature':'verified','image_sha256':meta['image_sha256'],
                      'local_image_compared':bool(args.image),'runtime_attestation':'not verified'}))


if __name__=='__main__':
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument('directory',type=Path)
    actions=cli.add_subparsers(dest='action',required=True)
    b=actions.add_parser('build')
    for opt in ('source','log','key'):
        b.add_argument('--'+opt,type=Path,required=True)
    b.add_argument('--expected',required=True)
    v=actions.add_parser('verify')
    v.add_argument('--pin',required=True)
    v.add_argument('--image',type=Path)
    args=cli.parse_args()
    try:
        (build if args.action=='build' else verify)(args)
    except (ValueError, KeyError, OSError, sp.CalledProcessError) as error:
        cli.exit(1,'REFUSED: '+str(error)+'\n')
