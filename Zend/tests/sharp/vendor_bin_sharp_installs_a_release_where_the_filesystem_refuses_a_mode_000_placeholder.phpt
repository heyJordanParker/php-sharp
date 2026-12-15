--TEST--
vendor/bin/sharp installs a release whose archive links bin/library-code to ../libexec on a filesystem that refuses tar's mode-000 placeholder, as a macOS folder mounted into a Linux container does, and a second call installs nothing
--SKIPIF--
<?php
if (PHP_OS_FAMILY !== 'Linux') die('skip LD_PRELOAD injects the refusal on Linux alone');
?>
--FILE--
<?php
// The refusal a macOS folder mounted into a Linux container gives: EACCES to an openat that creates a file of mode 000
// with O_CREAT|O_EXCL, the placeholder GNU tar writes first for a symlink whose target holds `..` (#2872).
$work = sys_get_temp_dir() . '/sharp-launcher-' . getmypid();
mkdir($work);
file_put_contents("$work/refuse.c", <<<'C'
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>

static int refused(int flags, mode_t mode)
{
    return (flags & O_CREAT) && (flags & O_EXCL) && (mode & 07777) == 0;
}

int openat(int directory, const char *path, int flags, ...)
{
    mode_t mode = 0;
    if (flags & O_CREAT) {
        va_list arguments;
        va_start(arguments, flags);
        mode = va_arg(arguments, mode_t);
        va_end(arguments);
        if (refused(flags, mode)) {
            errno = EACCES;
            return -1;
        }
    }
    int (*next)(int, const char *, int, ...) = dlsym(RTLD_NEXT, "openat");
    return next(directory, path, flags, mode);
}
C);
exec('cc -shared -fPIC -o ' . escapeshellarg("$work/refuse.so") . ' ' . escapeshellarg("$work/refuse.c") . ' -ldl 2>&1', $output, $status);
if ($status !== 0) {
    throw new RuntimeException(implode("\n", $output));
}

// A release archive laid out as each Linux release's: bin/library-code links to ../libexec/sharp/library-code, ahead of
// the folder it names, and bin/sharp prints the version.
$version = '9.9.9';
$triple = php_uname('m') . '-unknown-linux-gnu';
$name = "sharp-$version-$triple";
mkdir("$work/$name/bin", recursive: true);
mkdir("$work/$name/libexec/sharp/library-code/code", recursive: true);
file_put_contents("$work/$name/libexec/sharp/library-code/code/file", 'code');
file_put_contents("$work/$name/bin/sharp", "#!/bin/sh\necho \"sharp $version\"\n");
chmod("$work/$name/bin/sharp", 0755);
symlink('../libexec/sharp/library-code', "$work/$name/bin/library-code");
exec('tar -czf ' . escapeshellarg("$work/$name.tar.gz") . ' -C ' . escapeshellarg($work) . " $name/bin/sharp $name/bin/library-code $name/libexec");

// The package as Composer installs it: the launcher, its version, and the SHA-256 it pins.
$package = "$work/vendor/heyjordanparker/mago-sharp";
mkdir("$package/composer/bin", recursive: true);
copy(__DIR__ . '/../../../sharp/mago/composer/bin/sharp', "$package/composer/bin/sharp");
chmod("$package/composer/bin/sharp", 0755);
file_put_contents("$package/composer/bin/version", "$version\n");
file_put_contents("$package/composer/sha256sums.txt", hash_file('sha256', "$work/$name.tar.gz") . "  $name.tar.gz\n");

$run = 'SHARP_ARCHIVE_URL=' . escapeshellarg("file://$work/$name.tar.gz") . ' LD_PRELOAD=' . escapeshellarg("$work/refuse.so")
    . ' ' . escapeshellarg("$package/composer/bin/sharp") . ' --version 2>&1';
foreach (['first', 'second'] as $call) {
    exec($run, $output, $status);
    echo "$call call, exit $status:\n  ", implode("\n  ", $output), "\n";
    $output = [];
}
echo 'bin/library-code reads ', file_get_contents("$package/composer/bin/$triple/bin/library-code/code/file"), "\n";

exec('rm -rf ' . escapeshellarg($work));
?>
--EXPECTF--
first call, exit 0:
  Downloading sharp 9.9.9 for %s-unknown-linux-gnu...
  sharp 9.9.9
second call, exit 0:
  sharp 9.9.9
bin/library-code reads code
