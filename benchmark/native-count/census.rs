//! Scratch: for each package's lists in a folder, writes what stops each of its methods, a line each in `<place>.out`:
//! `ok`, or the construct, the word at it and its file.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = std::env::args().nth(1).ok_or("folder")?;
    let started = std::time::Instant::now();
    let threads = std::thread::available_parallelism()?.get();
    for place in 0..71 {
        let out = format!("{folder}/{place:02}.out");
        if std::path::Path::new(&out).exists() {
            continue;
        }
        if started.elapsed().as_secs() > 180 {
            println!("stopped before {place}");
            return Ok(());
        }
        let list = std::fs::read_to_string(format!("{folder}/{place:02}.methods"))?;
        let files: Vec<(String, Vec<u8>)> = std::fs::read_to_string(format!("{folder}/{place:02}.sources"))?
            .lines()
            .map(|file| std::fs::read(file).map(|source| (file.to_owned(), source)))
            .collect::<Result<_, _>>()?;
        let sources: Vec<(&str, &[u8])> =
            files.iter().map(|(file, source)| (file.as_str(), source.as_slice())).collect();
        let partial = format!("{folder}/{place:02}.partial");
        let done = std::fs::read_to_string(&partial).unwrap_or_default();
        let counted: std::collections::HashSet<&str> = done.lines().filter_map(|line| line.split('\t').next()).collect();
        let lines: Vec<&str> = list.lines().filter(|line| !counted.contains(line)).collect();
        let written = std::sync::Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(&partial)?);
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..threads {
                std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, || loop {
                    let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(line) = lines.get(at).filter(|_| started.elapsed().as_secs() < 180) else { break };
                    let mut parts = line.split(' ').skip(1);
                    let (Some(class), Some(method)) = (parts.next(), parts.next()) else { continue };
                    let lowered = std::panic::catch_unwind(|| {
                        mago_native::php::lower(&sources, class.as_bytes(), method.as_bytes(), 1).map(|_| ())
                    });
                    let result = match lowered {
                        Ok(Ok(())) => "ok".to_owned(),
                        Err(_) => "The compiler panicked\t\t".to_owned(),
                        Ok(Err(unsupported)) => {
                            let start = unsupported.offset as usize;
                            let source = sources.iter().find(|(file, _)| *file == unsupported.file);
                            let text = source.map_or(&[][..], |(_, source)| &source[start.min(source.len())..]);
                            // The word ends at the first stop after its first byte, so `$object->method` is whole.
                            let ends = |byte: &u8| matches!(byte, b'(' | b';' | b'\n' | b'[' | b',' | b')' | b'$' | b'\t');
                            let word = &text[..text.iter().skip(1).position(ends).map_or(text.len(), |at| at + 1)];
                            format!(
                                "{}\t{}\t{}",
                                unsupported.construct,
                                String::from_utf8_lossy(word),
                                unsupported.file
                            )
                        }
                    };
                    std::io::Write::write_all(&mut *written.lock().unwrap(), format!("{line}\t{result}\n").as_bytes()).unwrap();
                })
                .unwrap();
            }
        });
        if next.load(std::sync::atomic::Ordering::Relaxed) < lines.len() || started.elapsed().as_secs() >= 180 {
            println!("stopped in {place}");
            return Ok(());
        }
        std::fs::rename(&partial, &out)?;
        println!("{place} {} methods, {} sources, {}s", lines.len(), sources.len(), started.elapsed().as_secs());
    }
    println!("all done");

    Ok(())
}
