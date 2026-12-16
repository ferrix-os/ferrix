// Freestanding support for the pinned AWS-LC build. No host system calls.
#include <stddef.h>
#include <stdint.h>
#include <errno.h>
#include <limits.h>
#include <stdlib.h>
#include <stdarg.h>
#include <stdio.h>
#include <pthread.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#include <fcntl.h>
extern void fx_random(void *,size_t);
extern void fx_yield(void);
extern _Noreturn void fx_abort(void);
_Noreturn void abort(void){fx_abort();}
_Noreturn void __assert_fail(const char *a,const char *b,unsigned c,const char *d){abort();}
int getentropy(void *p,size_t n){
    if(n>256){errno=EIO;return -1;}
    if(n)fx_random(p,n);
    return 0;
}
// Linux-specific fork and VM generation probes are unavailable.
// AWS-LC falls back to fresh entropy rather than trusting a generation ID.
long sysconf(int name){return name==_SC_PAGESIZE?4096:(errno=EINVAL,-1);}
void *mmap(void *p,size_t n,int prot,int flags,int fd,off_t off){errno=ENOSYS;return MAP_FAILED;}
int madvise(void *p,size_t n,int advice){errno=ENOSYS;return -1;}
int munmap(void *p,size_t n){errno=ENOSYS;return -1;}
int stat(const char *name,struct stat *s){errno=ENOENT;return -1;}
int open(const char *name,int flags,...){errno=ENOSYS;return -1;}
int close(int fd){errno=EBADF;return -1;}
// No process environment for CPUID overrides.
char *getenv(const char *name){return NULL;}
int sscanf(const char *s,const char *fmt,...){return EOF;}
FILE *stderr;
int fprintf(FILE *stream,const char *fmt,...){errno=ENOSYS;return -1;}
int vsnprintf(char *s,size_t n,const char *fmt,va_list args){
    if(n)*s=0;
    errno=ENOSYS;return -1;
}
long strtol(const char *s,char **end,int base){
    const char *p=s;
    if(end)*end=(char*)s;
    if(base<0||base==1||base>36){errno=EINVAL;return 0;}
    while(*p==' '||(*p>=9&&*p<=13))p++;
    int neg=*p=='-';
    if(neg||*p=='+')p++;
    if((!base||base==16)&&*p=='0'&&(p[1]=='x'||p[1]=='X')&&
       ((p[2]>='0'&&p[2]<='9')||((p[2]|32)>='a'&&(p[2]|32)<='f'))){base=16;p+=2;}
    if(!base)base=*p=='0'?8:10;
    unsigned long v=0,limit=(unsigned long)LONG_MAX+neg;
    int overflow=0;
    for(;;p++){
        unsigned c=(unsigned char)*p,lower=c|32;
        unsigned d=c>='0'&&c<='9'?c-'0':lower>='a'&&lower<='z'?lower-'a'+10:36;
        if(d>=(unsigned)base)break;
        if(v>(limit-d)/base)overflow=1;
        else v=v*base+d;
        if(end)*end=(char*)(p+1);
    }
    if(overflow){errno=ERANGE;return neg?LONG_MIN:LONG_MAX;}
    if(neg&&v==limit)return LONG_MIN;
    return neg?-(long)v:(long)v;
}
// Ferrix owns these opaque objects. Zero is the static unlocked state.
typedef int word __attribute__((may_alias));
static int take(word *p,int write){
    for(;;){
        int n=__atomic_load_n(p,__ATOMIC_RELAXED);
        if(n>=0 && n<INT_MAX && (!write||!n) &&
           __atomic_compare_exchange_n(p,&n,write?-1:n+1,0,__ATOMIC_ACQUIRE,__ATOMIC_RELAXED))return 0;
        fx_yield();
    }
}
static int release(word *p){
    if(__atomic_load_n(p,__ATOMIC_RELAXED)<0)__atomic_store_n(p,0,__ATOMIC_RELEASE);
    else __atomic_fetch_sub(p,1,__ATOMIC_RELEASE);
    return 0;
}
int pthread_rwlock_init(pthread_rwlock_t *l,const pthread_rwlockattr_t *attr){
    if(attr)return EINVAL;
    __atomic_store_n((word*)l,0,__ATOMIC_RELAXED);return 0;
}
int pthread_rwlock_destroy(pthread_rwlock_t *l){return __atomic_load_n((word*)l,__ATOMIC_RELAXED)?EBUSY:0;}
int pthread_rwlock_rdlock(pthread_rwlock_t *l){return take((word*)l,0);}
int pthread_rwlock_wrlock(pthread_rwlock_t *l){return take((word*)l,1);}
int pthread_rwlock_unlock(pthread_rwlock_t *l){return release((word*)l);}
int pthread_mutex_lock(pthread_mutex_t *l){return take((word*)l,1);}
int pthread_mutex_unlock(pthread_mutex_t *l){return release((word*)l);}
int pthread_once(pthread_once_t *p,void(*init)(void)){
    int expected=0;
    if(__atomic_compare_exchange_n(p,&expected,1,0,__ATOMIC_ACQUIRE,__ATOMIC_RELAXED)){
        init();__atomic_store_n(p,2,__ATOMIC_RELEASE);
    }else while(__atomic_load_n(p,__ATOMIC_ACQUIRE)!=2)fx_yield();
    return 0;
}
