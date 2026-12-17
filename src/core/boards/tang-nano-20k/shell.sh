#!/bin/bash
set -eu
out=$PWD/build
mkdir -p "$out"
work=$(mktemp -d)
cd "$work"
mkdir tools
p=$PWD
export PATH=$p/tools/usr/bin:$PATH
g=riscv64-unknown-elf
if ! command -v $g-gcc; then
 apt-get download gcc-riscv64-unknown-elf binutils-riscv64-unknown-elf
 echo "47d4670801c391c65513e2002a19280c6bbdba158f5a467ac5100bff813de0e3  $(echo gcc*.deb)" | sha256sum -c
 echo "d42d42efdaa0563155d0e1263675852255b20864cc525db9265247a5dec2ce30  $(echo binutils*.deb)" | sha256sum -c
 for deb in *.deb; do dpkg-deb -x "$deb" tools; done
fi
lib=$($g-gcc -march=rv64i -mabi=lp64 -print-libgcc-file-name)
flags="-march=rv64ia -mabi=lp64 -Os -D__linux__ -mcmodel=medany -fno-stack-protector -fno-pic -fno-pie -ffunction-sections -fdata-sections -mno-relax"
ref=$HOME/.local/share/ferrix/ferrousli-ref/musl-1.2.5
(
 cd "$ref"
 echo "aa6574f8049f80f3b0a464bc20ab377a57bc0d3464478ac7ccb500f10002cd78  configure" | sha256sum -c
 echo "58c8b95c68d5326c747e26e7b4ff51560d72fc881fa5492d85f8dcf9af17ab9e  Makefile" | sha256sum -c
 test "$(find arch include src crt tools -type f | LC_ALL=C sort | xargs sha256sum | sha256sum | cut -d' ' -f1)" = f88db8d74c50261cd0554bfa402e130119b2bb3dd6f0a018e847c7e0a80a25ef
)
if ! test -f musl/lib/libc.a; then
 mkdir -p libc
 cd libc
 ~/.local/share/ferrix/ferrousli-ref/musl-1.2.5/configure --target=riscv64-linux-musl --prefix=$p/musl --disable-shared CC="$g-gcc $flags" AR=$g-ar RANLIB=$g-ranlib LIBCC="$lib"
 make -j16
 make install
 cd ..
fi
src=~/.local/share/ferrix/busybox/ferrousli/src/busybox-1.37.0.tar.bz2
echo "3311dff32e746499f4df0d5df04d7eb396382d7e108bb9250e7b519b837043a4  $src" | sha256sum -c
cat > bb-gcc <<EOF
#!/bin/bash
cc="$g-gcc $flags -nostdinc -isystem $p/musl/include -isystem $($g-gcc -print-file-name=include) -idirafter /usr/include"
case " \$* " in
 *" -c "*|*" -E "*|*" -S "*|*" -v "*|*" --version "*) exec \$cc "\$@";;
esac
exec \$cc -nostdlib -static -Wl,--gc-sections,-z,max-page-size=4096,--no-relax,-Ttext-segment=0x10000 -L$p/musl/lib $p/musl/lib/crt1.o $p/musl/lib/crti.o "\$@" -lc $lib -lc $p/musl/lib/crtn.o
EOF
chmod +x bb-gcc
for bin in ar nm strip objcopy objdump ld as; do ln -sf "$(command -v $g-$bin)" bb-$bin; done
test -d busybox-1.37.0 || tar xf "$src"
cd busybox-1.37.0
# Freeze generated build metadata at the timestamp of the bench ELF.
export SOURCE_DATE_EPOCH=1797534563 TZ=Europe/Berlin
make allnoconfig
sed -i -E 's/^# CONFIG_(STATIC|LS|FEATURE_LS_RECURSIVE|FEATURE_LS_SORTFILES|CAT|MKDIR|RMDIR|MV|LN|RM|ASH|SH_IS_ASH|ASH_INTERNAL_GLOB|ASH_BASH_COMPAT|ASH_ECHO|ASH_PRINTF|ASH_TEST|FEATURE_SH_MATH|FEATURE_SH_MATH_64) is not set/CONFIG_\1=y/;s/CONFIG_SH_IS_NONE=y/# CONFIG_SH_IS_NONE is not set/' .config
yes "" | make oldconfig
sed -i '/^#define AUTOCONF_TIMESTAMP /c#define AUTOCONF_TIMESTAMP "2026-12-17 20:09:23 CET"' include/autoconf.h
make -j12 CROSS_COMPILE=$p/bb- busybox
cp .config "$out/ash.config"
cp busybox "$out/"
$g-readelf -l busybox
