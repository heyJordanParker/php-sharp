# Capabilities

A test's page:
- Runs the app's own HTML, CSS and JavaScript, with modules, custom elements, `fetch`, forms, cookies, storage and history.
- Runs the pages in its iframes, which talk to it by `postMessage` and keep to their own origin.
- Runs workers.
- Shows the shadow trees of its components, with their own styles, slots and parts.
- Runs WebAssembly.
- Draws on canvases, such as its charts, and reads their pixels.
- Keeps records in IndexedDB from one page to the next.
- Waits for nothing: a timer, a transition or a debounce of the page passes at once, and the test's clock with it.
- Gives a run the same page each time: its time, its random numbers, its fonts and its zone are the test's.
- Says what it lacks: a test that needs a feature the browser doesn't have fails with the feature's name.

A test:
- Clicks, types, drags, scrolls, chooses, checks and uploads as a person does, on what a person could reach.
- Writes in a rich text editor as a person does, with its caret, its selection, its shortcuts and its undo.
- Uses an element in an iframe as one of the page itself.
- Uses an element in a shadow tree as one of the page itself.
- Finds an element by its role, label, text, placeholder, alternative text, title, test id or a CSS selector.
- Reads a page once it is at rest, so it never reads a page that still loads.
- Draws the window, the whole page or one element as a PNG.
- Answers a request to another server in place of it.

Not yet: sockets, WebGL, shared and service workers, and a popup as a page of its own.
