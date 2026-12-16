from pathlib import Path
import os,shutil
root=Path(os.environ['BASE'])/'baseline/crates'
db=Path('db')
manifest=db/'Cargo.toml'
s=manifest.read_text()
if 'uuid=' not in s:
    manifest.write_text(s.replace('[patch.crates-io]', '''uuid={version="1",features=["v7"]}
serde={version="1",features=["derive"]}
tracing="0.1"
thiserror="2"
[patch.crates-io]'''))
for name in ['storage','ids.rs']:
    p=root/'runtime/src'/name
    if p.is_file(): shutil.copyfile(p,db/name)
    else: shutil.copytree(p,db/name,dirs_exist_ok=True)
schemas=[]
for service,path in [('userdata','accounts'),('permissions','lib'),('moderation','lib')]:
    src=(root/f'services/{service}/src/{path}.rs').read_text()
    start=src.index("const SCHEMA: &[Migration<'static>]")
    code=src[start:src.index('];',start)+2]
    assert code.count('Migration::new(')==(2 if service=='userdata' else 1)
    schemas.append(code.replace('const SCHEMA:',f'const {service.upper()}:'))
(db/'migrations.rs').write_text('\n'.join(schemas))
