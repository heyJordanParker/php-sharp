# browser-engine

- What a page sees: Chrome. Each page of `tests/pages` is compared with it.
- What a test does and waits for: Playwright, with its locators and its checks before an action.
- A page's time: the discrete-event simulation of FoundationDB's tests, where waiting passes at once.
