<?php

class Entry
{
    private static function say(mixed ...$values): void
    {
        echo implode(' ', array_map('json_encode', $values)), "\n";
    }

    public static function run(): void
    {
        $base = sys_get_temp_dir() . '/sharp-files-' . bin2hex(random_bytes(6));
        self::say(mkdir("$base/one/two", 0777, true), is_dir("$base/one"), chdir($base), basename(getcwd()) === basename($base));
        self::lines();
        self::tables();
        self::folders();
        self::links();
        self::missing();
        self::streams();
        self::clear($base);
        self::say(is_dir($base));
    }

    private static function lines(): void
    {
        $file = fopen('lines.txt', 'w+');
        self::say(fwrite($file, "first\nsecond\nthird"), ftell($file), rewind($file), fgets($file), fgetc($file));
        self::say(fseek($file, -3, SEEK_END), fread($file, 10), feof($file), ftruncate($file, 8), fstat($file)['size']);
        self::say(fclose($file), file('lines.txt', FILE_IGNORE_NEW_LINES), filesize('lines.txt'));
        $file = fopen('lines.txt', 'a+');
        self::say(fputs($file, "!\n"), fflush($file), fseek($file, 0), stream_get_contents($file), fclose($file));
        self::say(file_put_contents('lines.txt', ['a', 'b'], FILE_APPEND), file_get_contents('lines.txt', false, null, 6, 4));
        self::say(@fopen('lines.txt', 'x'), fopen('new.txt', 'x') !== false, md5_file('lines.txt'));
        clearstatcache();
        self::say(fileperms('new.txt') & 0100000, is_writable('new.txt'), touch('new.txt', 1000000000), filemtime('new.txt'));
    }

    private static function tables(): void
    {
        $file = fopen('table.csv', 'w');
        foreach ([['name', 'said'], ['Ada', 'a "b", c'], ['Bob', "two\nlines"]] as $row) {
            fputcsv($file, $row, escape: '');
        }
        fclose($file);
        $file = fopen('table.csv', 'r');
        while (($row = fgetcsv($file, escape: '')) !== false) {
            self::say($row);
        }
        fclose($file);
        $read = new SplFileInfo('table.csv');
        self::say($read->getExtension(), $read->getSize(), $read->isFile(), $read->isWritable(), $read->getType());
    }

    private static function folders(): void
    {
        foreach (['b.txt', 'a.txt', 'a.md', '.hidden', 'one/c.txt', 'one/two/d.txt'] as $name) {
            file_put_contents($name, $name);
        }
        self::say(scandir('.'), scandir('one', SCANDIR_SORT_DESCENDING));
        self::say(glob('*.txt'), glob('{a,b}.*', GLOB_BRACE), glob('*', GLOB_ONLYDIR), glob('[!a]*.txt'), glob('o*/*'));
        self::say(glob('none*'), glob('.h*'), glob('on[[:alpha:]]', GLOB_MARK));
        $found = [];
        $files = new RecursiveIteratorIterator(new RecursiveDirectoryIterator('one', FilesystemIterator::SKIP_DOTS));
        foreach ($files as $file) {
            $found[] = $file->getPathname();
        }
        sort($found);
        self::say($found);
        $folder = opendir('one');
        $names = [];
        while (($name = readdir($folder)) !== false) {
            $names[] = $name;
        }
        closedir($folder);
        sort($names);
        self::say($names);
        self::say(rename('a.md', 'one/a.md'), file_exists('a.md'), copy('one/a.md', 'z.md'), filetype('one'), filetype('z.md'));
        self::say(@rmdir('one'), is_dir('one'), rmdir('one/two') ?: error_get_last()['message']);
    }

    private static function links(): void
    {
        self::say(symlink('a.txt', 'link'), is_link('link'), readlink('link'), file_get_contents('link'), filetype('link'));
        self::say(link('a.txt', 'hard'), stat('hard')['nlink'], basename(realpath('link')), unlink('link'), is_file('a.txt'));
    }

    private static function missing(): void
    {
        self::say(file_get_contents('none.txt'));
        self::say(fopen('no/where.txt', 'w'));
        self::say(unlink('none.txt'), rename('none.txt', 'some.txt'), mkdir('one'), rmdir('none'), filesize('none.txt'));
        self::say(scandir('none'), file_exists('none.txt'), is_readable('none.txt'), realpath('none.txt'));
    }

    private static function streams(): void
    {
        $memory = fopen('php://memory', 'w+');
        self::say(fwrite($memory, 'held'), rewind($memory), stream_get_contents($memory), fclose($memory));
        $kept = tmpfile();
        fwrite($kept, "x=1\ny=2\n");
        rewind($kept);
        self::say(fscanf($kept, 'x=%d'), stream_get_line($kept, 100, "\n"), stream_get_meta_data($kept)['mode']);
        $from = fopen('a.txt', 'r');
        $to = fopen('php://output', 'w');
        self::say(stream_copy_to_stream($from, $to), fclose($from), fclose($to));
        self::say(readfile('b.txt'), is_resource(STDIN), stream_isatty(STDOUT));
    }

    private static function clear(string $folder): void
    {
        foreach (array_diff(scandir($folder), ['.', '..']) as $name) {
            is_dir("$folder/$name") ? self::clear("$folder/$name") : unlink("$folder/$name");
        }
        rmdir($folder);
    }
}
