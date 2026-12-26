# The trials that tell a wait from a queue

The first program ran one test at a time, on a Mac at a load of 197 on 12 processors, and on Linux with 128 busy programs on 32 processors:

```text title="Seconds"
                                       macOS                   Linux
                                 clock  work  waiting    clock  work  waiting
a calculation of one second       5.81  1.00     0.00     5.93  1.00     0.00
a server that never answers       2.00  0.00     1.94     2.00  0.00     1.91
the same, asked 20 times          2.07  0.02     2.04     2.03  0.02     1.92
20 programs, one after another    7.52  1.02     0.00     1.70  1.01     0.00
20 programs of another program   11.30  1.02     0.00     2.02  1.01     0.00
4 threads, then a wait of 2      12.94  4.00     1.94     5.92  4.00     2.01
```

A single wait is right within 0.1 seconds.

The second program ran many short tests in 8 processes, whose waits are known, at a load of 139 on the Mac and beside the same 128 programs on Linux:

```text title="Seconds of waiting, seen and real"
                                          real    macOS   Linux idle   Linux busy
216 tests that wait 0.080 each           17.28    16.70        17.32        17.24
216 tests that wait 0.020 each            4.32     4.94         4.80         4.49
800 tests that wait 0.005 each            4.00     4.63         3.70         4.05
1,000 tests that only calculate           0.00     0.00         0.00         0.00
```

## Short waits, and the cost of a look

- **So many short waits add up to the right sum.** Each look counts for the time since the last one, for every test process that waits then. A wait of 5 milliseconds is seen in some looks and missed in others, and the run's sum comes out right. The time between two looks varies, so it never keeps step with the tests.
- **What it costs:** about 0.2 thousandths of a processor second for each look on Linux and 0.4 on macOS, with 8 test processes. A run of 0.48 seconds gets about 20 looks, so 4 to 8 thousandths.

## The programs

Build the first two with `cc -O2`, with `-lpthread` on Linux, and run it beside busy programs.

The first runs one test at a time, and looks whether any thread of it, or of a program it started, can run.

```c title="looks.c"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <poll.h>
#include <dirent.h>
#include <pthread.h>
#include <sys/wait.h>
#include <sys/resource.h>
#ifdef __APPLE__
#include <libproc.h>
static int can_run(pid_t g){pid_t p[512];int n=proc_listpids(PROC_PGRP_ONLY,g,p,sizeof p)/sizeof(pid_t);
 for(int i=0;i<n;i++){struct proc_taskinfo t;if(p[i]&&proc_pidinfo(p[i],PROC_PIDTASKINFO,0,&t,sizeof t)==sizeof t&&t.pti_numrunning>0)return 1;}return 0;}
#else
static int can_run(pid_t g){DIR*d=opendir("/proc");struct dirent*e;int r=0;while(!r&&(e=readdir(d))){int p=atoi(e->d_name);if(!p||getpgid(p)!=g)continue;
 char f[64];snprintf(f,64,"/proc/%d/task",p);DIR*t=opendir(f);struct dirent*x;while(t&&!r&&(x=readdir(t))){if(x->d_name[0]=='.')continue;char q[400];snprintf(q,400,"%s/%s/stat",f,x->d_name);FILE*h=fopen(q,"r");if(!h)continue;
 char b[512];size_t n=fread(b,1,511,h);b[n]=0;fclose(h);char*c=strrchr(b,')');if(c&&c[2]=='R')r=1;}if(t)closedir(t);}closedir(d);return r;}
#endif
static double at(clockid_t c){struct timespec t;clock_gettime(c,&t);return t.tv_sec+t.tv_nsec/1e9;}
static void burn(double s){double e=at(CLOCK_THREAD_CPUTIME_ID)+s;while(at(CLOCK_THREAD_CPUTIME_ID)<e){}}
static void silent_server(int ms){int p[2];pipe(p);struct pollfd f={p[0],POLLIN,0};poll(&f,1,ms);close(p[0]);close(p[1]);}
static void*bt(void*a){burn(1);return 0;}
static void sub(double s){pid_t p=fork();if(!p){burn(s);_exit(0);}waitpid(p,0,0);}
static void scene(int k){
 if(k==0)burn(1);
 if(k==1)silent_server(2000);
 if(k==2)for(int i=0;i<20;i++){burn(.001);silent_server(100);}
 if(k==3)for(int i=0;i<20;i++)sub(.05);
 if(k==4){pid_t p=fork();if(!p){for(int i=0;i<20;i++)sub(.05);_exit(0);}waitpid(p,0,0);}
 if(k==5){pthread_t t[4];for(int i=0;i<4;i++)pthread_create(t+i,0,bt,0);for(int i=0;i<4;i++)pthread_join(t[i],0);silent_server(2000);}
}
int main(){const char*name[]={"calculate","silent server","ask 20 times","20 programs","nested programs","4 threads, wait"};
 printf("%-16s %6s %6s %8s %6s\n","","clock","work","waiting","looks");
 for(int k=0;k<6;k++){fflush(stdout);int end[2];pipe(end);double start=at(CLOCK_MONOTONIC),last=start,w=0,c0=at(CLOCK_PROCESS_CPUTIME_ID);int looks=0,st;struct rusage u;
  pid_t p=fork();if(!p){setpgid(0,0);close(end[0]);scene(k);_exit(0);}
  setpgid(p,p);close(end[1]);struct pollfd f={end[0],POLLIN,0};
  while(poll(&f,1,100)==0){int r=can_run(p);double n=at(CLOCK_MONOTONIC);looks++;if(!r)w+=n-last;last=n;}
  double n=at(CLOCK_MONOTONIC),c=at(CLOCK_PROCESS_CPUTIME_ID)-c0;wait4(p,&st,0,&u);
  printf("%-16s %6.2f %6.2f %8.2f %6d  %.0f us each\n",name[k],n-start,u.ru_utime.tv_sec+u.ru_stime.tv_sec+(u.ru_utime.tv_usec+u.ru_stime.tv_usec)/1e6,w,looks,looks?c/looks*1e6:0);close(end[0]);}
}
```

The second runs many tests in 8 processes: `./many <tests for each process> <seconds of work> <milliseconds of waiting>`.

```c title="many.c"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <poll.h>
#include <dirent.h>
#include <pthread.h>
#include <sys/wait.h>
#include <sys/resource.h>
#ifdef __APPLE__
#include <libproc.h>
static int can_run(pid_t g){pid_t p[512];int n=proc_listpids(PROC_PGRP_ONLY,g,p,sizeof p)/sizeof(pid_t);
 for(int i=0;i<n;i++){struct proc_taskinfo t;if(p[i]&&proc_pidinfo(p[i],PROC_PIDTASKINFO,0,&t,sizeof t)==sizeof t&&t.pti_numrunning>0)return 1;}return 0;}
#else
#include <dirent.h>
static int tree(int p){char f[64];snprintf(f,64,"/proc/%d/task",p);DIR*t=opendir(f);struct dirent*x;int r=0;
 while(t&&!r&&(x=readdir(t))){if(x->d_name[0]=='.')continue;char q[400],b[4096];snprintf(q,400,"%s/%s/stat",f,x->d_name);FILE*h=fopen(q,"r");if(!h)continue;size_t n=fread(b,1,4095,h);b[n]=0;fclose(h);
  char*c=strrchr(b,')');if(c&&c[2]=='R'){r=1;break;}snprintf(q,400,"%s/%s/children",f,x->d_name);h=fopen(q,"r");if(!h)continue;n=fread(b,1,4095,h);b[n]=0;fclose(h);
  for(char*y=strtok(b," ");y&&!r;y=strtok(0," "))if(atoi(y))r=tree(atoi(y));}
 if(t)closedir(t);return r;}
static int can_run(pid_t g){return tree(g);}
#endif
static double at(clockid_t c){struct timespec t;clock_gettime(c,&t);return t.tv_sec+t.tv_nsec/1e9;}
static void burn(double s){double e=at(CLOCK_THREAD_CPUTIME_ID)+s;while(at(CLOCK_THREAD_CPUTIME_ID)<e){}}
static void silent_server(int ms){int p[2];pipe(p);struct pollfd f={p[0],POLLIN,0};poll(&f,1,ms);close(p[0]);close(p[1]);}
static void*bt(void*a){burn(1);return 0;}
static void sub(double s){pid_t p=fork();if(!p){burn(s);_exit(0);}waitpid(p,0,0);}

int main(int argc,char**argv){int W=8,T=atoi(argv[1]);double work=atof(argv[2]);int ms=atoi(argv[3]);
 int end[2];pipe(end);pid_t p[64];double start=at(CLOCK_MONOTONIC),last=start,c0=at(CLOCK_PROCESS_CPUTIME_ID),w=0;int looks=0,st;unsigned seed=7;
 for(int i=0;i<W;i++){p[i]=fork();if(!p[i]){setpgid(0,0);close(end[0]);for(int t=0;t<T;t++){burn(work);if(ms)silent_server(ms);}_exit(0);}setpgid(p[i],p[i]);}
 close(end[1]);struct pollfd f={end[0],POLLIN,0};int up[64];for(int i=0;i<W;i++)up[i]=1;
 while(poll(&f,1,15+rand_r(&seed)%21)==0){double n=at(CLOCK_MONOTONIC);looks++;for(int i=0;i<W;i++)if(up[i]){siginfo_t s;s.si_pid=0;waitid(P_PID,p[i],&s,WEXITED|WNOHANG|WNOWAIT);if(s.si_pid==p[i]){up[i]=0;continue;}if(!can_run(p[i]))w+=n-last;}last=n;}
 double c=at(CLOCK_PROCESS_CPUTIME_ID)-c0,u=0,n=at(CLOCK_MONOTONIC);for(int i=0;i<W;i++){struct rusage r;wait4(p[i],&st,0,&r);u+=r.ru_utime.tv_sec+r.ru_stime.tv_sec+(r.ru_utime.tv_usec+r.ru_stime.tv_usec)/1e6;}
 printf("%5d tests, each %.3f of work and %.3f waiting: clock %6.2f  work %6.2f  waiting %6.2f, really %6.2f  (%d looks, %.1f ms)\n",W*T,work,ms/1000.,n-start,u,w,W*T*ms/1000.,looks,c*1000);}
```

The third program asks a server on the same computer that works 1 second twice, then sleeps for 2. The server and the test each stand in line, with 80 busy programs on the Mac's 20 processors and 128 on Linux's 8. The test starts with a sleep of 0.5 seconds, part of which passes before the looks begin, so 2.0 to 2.5 is right:

```text title="Seconds"
                                  clock   the test alone   with its server
macOS, idle                        4.01             4.01              2.12
macOS, busy                       11.70            11.70              2.09
Linux, idle                        4.51             4.51              2.52
Linux, busy                       32.87            32.85              2.01
```

The fourth starts four workers of 2 seconds each side by side, then works 1 second alone. An idle machine takes 3.0:

```text title="Seconds, on macOS"
              clock    work   side by side counted once
idle           3.31    9.09                        3.02
80 busy       20.12    9.22                        3.10
```

Finding the server of a connection took 3 ms on the clock on Linux. On macOS `lsof` took 0.6 seconds, so `sharp test` asks the system's own calls.
