# The trial that tells work, queue and wait apart

Build it with `cc -O2`, and run it with `work`, `sleep`, `poll` or `cost`.

```c title="work-queue-wait.c"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <fcntl.h>
#ifdef __APPLE__
#include <libproc.h>
#include <mach/mach_time.h>
static double tb;
static void rd(double*run,double*able){struct rusage_info_v4 r;proc_pid_rusage(getpid(),RUSAGE_INFO_V4,(rusage_info_t*)&r);
 if(!tb){mach_timebase_info_data_t t;mach_timebase_info(&t);tb=(double)t.numer/t.denom/1e9;}
 *run=(r.ri_user_time+r.ri_system_time)*tb;*able=r.ri_runnable_time*tb;}
#else
static int fd=-1;
static void rd(double*run,double*able){char b[128];unsigned long long a,q;if(fd<0)fd=open("/proc/self/schedstat",O_RDONLY);
 ssize_t n=pread(fd,b,127,0);b[n>0?n:0]=0;sscanf(b,"%llu %llu",&a,&q);*run=a/1e9;*able=(a+q)/1e9;}
#endif
static double now(){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}
static double cpu(){struct timespec t;clock_gettime(CLOCK_PROCESS_CPUTIME_ID,&t);return t.tv_sec+t.tv_nsec/1e9;}
int main(int c,char**v){double r0,a0,r1,a1;const char*m=v[1];
 if(!strcmp(m,"cost")){double t=cpu();for(int i=0;i<100000;i++)rd(&r0,&a0);printf("one read %.2f us\n",(cpu()-t)/100000*1e6);return 0;}
 rd(&r0,&a0);double t0=now();
 if(!strcmp(m,"work")){double e=cpu()+1;while(cpu()<e);}
 if(!strcmp(m,"sleep"))usleep(2000000);
 if(!strcmp(m,"poll"))for(int i=0;i<20;i++){double e=cpu()+0.001;while(cpu()<e);usleep(100000);}
 double t=now()-t0;rd(&r1,&a1);
 printf("%-6s clock %.2f  work %.2f  queued %.2f  wait %.2f\n",m,t,r1-r0,(a1-a0)-(r1-r0),t-(a1-a0));}
```
