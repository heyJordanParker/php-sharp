# The index of a save's store

- **A save reads rows.** A row holds a declaration, its file and the files that use it, or a file's size, time and hash. It is found by binary search in 4 MB. Only the file rows are all read, 0.9 MB.
- **A save writes one layer:** its new answers, measured at 12 to 43 KB, and the rows it changed. A reader asks the newest layer first. After 50 layers a build joins them, as the store joins its packs today.
- **An object is right, and the index follows it.** One rename publishes a layer with its objects, so a stopped build leaves the last whole one. A damaged index is made again from the objects. A first build publishes a layer every 500 files, and a stopped one goes on from there.
- **Two builds at once:** the second waits on today's write lock, then starts from the first one's layer.
- **`sharp test`** walks the index back from each changed declaration to the tests that reach it, and counts the rest as skipped.
- **A project's check** is asked again about a file when the file is, or a declaration the check read changed.
