// Linux's numbers of why a call of a file fails, which the module has the words for.
const WHY = {
  EPERM: 1, ENOENT: 2, EIO: 5, EBADF: 9, EAGAIN: 11, EACCES: 13, EEXIST: 17, EXDEV: 18, ENOTDIR: 20, EISDIR: 21,
  EINVAL: 22, EMFILE: 24, ENOSPC: 28, EROFS: 30, EPIPE: 32, ENAMETOOLONG: 36, ENOSYS: 38, ENOTEMPTY: 39, ELOOP: 40,
};

/** What the module asks of files, by `fs`, which is Node's or has the same functions. */
const fileImports = (fs, at, numbers) => {
  let found;
  const path = (start, length) => {
    try {
      return decoder.decode(at(start, length));
    } catch {
      throw { code: 'EILSEQ' };
    }
  };
  const tries = (does) => (...given) => {
    try {
      return (fs ? does(...given) : -WHY.ENOSYS) ?? 0;
    } catch (error) {
      if (!error?.code) throw error;
      // A read of standard input where it ended fails so on Windows.
      if (error.code === 'EOF') return 0;
      return error.code === 'EILSEQ' ? -84 : -(WHY[error.code] ?? WHY.EIO);
    }
  };
  const all = {
    file_open: (start, length, uses, mode) => {
      const { O_RDONLY, O_WRONLY, O_RDWR, O_APPEND, O_CREAT, O_EXCL, O_TRUNC } = fs.constants;
      const writes = uses & 6;
      const flags = (writes ? (uses & 1 ? O_RDWR : O_WRONLY) : O_RDONLY)
        | (uses & 4 && O_APPEND) | (uses & 8 && O_CREAT) | (uses & 16 && O_EXCL) | (uses & 32 && O_TRUNC);
      return fs.openSync(path(start, length), flags, mode);
    },
    file_read: (file, start, length, place) => fs.readSync(file, at(start, length), 0, length, place < 0 ? null : place),
    file_write: (file, start, length, place) =>
      fs.writeSync(file, at(start, length), 0, length, place < 0 ? null : place),
    file_close: (file) => fs.closeSync(file),
    file_terminal: (file) => (globalThis.process?.getBuiltinModule?.('node:tty')?.isatty(file) ? 1 : 0),
    file_resize: (file, length) => fs.ftruncateSync(file, length),
    file_status: (file, start, length, to) => {
      const told = file >= 0 ? fs.fstatSync(file)
        : file === -2 ? fs.lstatSync(path(start, length)) : fs.statSync(path(start, length));
      const seconds = (time) => Math.floor(time / 1000);
      numbers(to, 13).set([
        told.dev, told.ino, told.mode, told.nlink, told.uid, told.gid, told.rdev, told.size,
        seconds(told.atimeMs), seconds(told.mtimeMs), seconds(told.ctimeMs), told.blksize ?? 0, told.blocks ?? 0,
      ].map(Number));
    },
    file_ask: (asked, start, length) => {
      const name = path(start, length);
      found = encoder.encode([
        () => fs.readdirSync(name).join('/'),
        () => fs.realpathSync(name),
        () => fs.readlinkSync(name),
      ][asked]());
      return found.length;
    },
    file_change: (change, start, length, other, otherLength, one, two) => {
      const [name, to] = [path(start, length), path(other, otherLength)];
      [
        () => fs.mkdirSync(name, { mode: one, recursive: two === 1 }),
        () => fs.rmdirSync(name),
        () => fs.unlinkSync(name),
        () => fs.renameSync(name, to),
        () => fs.symlinkSync(name, to),
        () => fs.linkSync(name, to),
        () => fs.chmodSync(name, one),
        () => fs.utimesSync(name, one, two),
        () => fs.accessSync(name, one),
      ][change]();
    },
    file_space: (start, length, free) => {
      const told = fs.statfsSync(path(start, length));
      return told.bsize * (free ? told.bavail : told.blocks);
    },
  };
  for (const name in all) all[name] = tries(all[name]);
  return { ...all, file_take: (start) => at(start, found.length).set(found) };
};

