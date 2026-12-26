# The trial that tells a wait from a queue

Build it with `cc -O2`, with `-lpthread` on Linux, and run it beside busy programs. It looks ten times a second whether any thread of a test, or of a program it started, can run.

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
