# An MCP tool has its own name, and answers structured content, a refusal or awaited work

The thread is #th_jrxnayyhlwak.

## Problem

Constructor's agents call 46 tools with names such as `swipe.get`. Its whole backend moves to PHP# in one switch, and the switch can't finish while PHP# can't serve those tools.

I ran an MCP server on 0.24.125 with one tool of each kind. Three of the four gaps are in what a tool answers:

| The tool | What the agent gets today |
| --- | --- |
| returns a struct | its JSON as text, with no `outputSchema` and no `structuredContent` |
| is `async` | `{}`, and no error. The work never runs |
| returns `Result.Err` | `{"error":{"message":"a is negative"}}`, marked `"isError":false` |
| needs the name `swipe.get` | nothing: a tool's name is its method's name, which can't hold a dot |

A tool that reads a database awaits it, so today no such tool answers.

Source: Constructor's request in #th_jrxnayyhlwak, from the redesign in #th_6zsttuuik6kv.

## Sharp.Net

`sharp/composer/library/Sharp/Net`, with the tool table `sharp/mago` writes, `ext/sharp`, and section 29 of `docs/spec.md`.

### Capabilities

```diff
+ - A PHP# developer can give an MCP tool its own name.
+ - A PHP# developer can answer an MCP tool's call with structured content, or with a refusal.
+ - A PHP# developer can await in an MCP tool.
```

### Precedent

```diff
+ - MCP tools: the official C# MCP SDK, `McpServerTool`.
```

Its `Name` is the tool's own name. Its output schema is inferred from the method's return type, and a task is awaited.

**One deviation:** the SDK sends structured content only with `UseStructuredContent = true`. PHP# sends it for every tool that returns a struct, because the return type already says so, and the text stays beside it as the MCP specification asks.

### API changes

```diff
  [Attribute(Attribute.TARGET_METHOD)]
  public class McpTool
  {
      public McpTool(
          public string description { get; },
+         public string? name { get; } = null,
      ) {}
  }
```

```csharp
[McpTool("Reads one swipe.", name: "swipe.get")]
public async Result<Swipe, SwipeNotFound> get(SwipeId id)
```

What `tools/list` and `tools/call` give for each return type:

| The method returns | `outputSchema` | The answer |
| --- | --- | --- |
| a struct | the struct's JSON Schema, as `inputSchema` has | `structuredContent`, and the same JSON as text |
| `Result<T, TError>` | what `T` gives | what `T` gives, or the error's `message` as text with `"isError": true` |
| `string` | none | the text, as today |
| any other type | none | its JSON as text, as today |

An `async` method gives what its awaited value gives.

### Depends on

unchanged.

## Overlaps

None. #th_h4xjl7346qhj will let other requests run while a tool waits, and changes nothing here.

## UX changes

Three new compile errors:

```text
error: `Tools.get` names its tool `swipe get`. A tool's name has 1 to 128 of the characters A-Z, a-z,
0-9, `_`, `-` and `.`.
```

```text
error: `Tools.get` and `Tools.read` are both the tool `swipe.get`. Give one another name.
```

```text
error: `Tools.tree` returns `Node`, which refers to itself, so its tool has no output schema. Return a
struct without the cycle.
```

A tool with no `name` keeps its method's name, so no server's tool changes its name.

**Two answers change for a server that runs today:** a tool that returns `Result.Ok` answers `T`'s JSON in place of `{"value": …}`, and one that returns `Result.Err` answers a refusal.

## Architecture

1. **One Precedent:** the C# MCP SDK. ASP.NET Core stays the server's.
2. **From first principles** an agent needs a tool's name, what it takes, what it gives, and whether it worked. The method's signature holds the last three.
3. **Today's Architecture supports it.** The build already writes a table of each tool's name, method, description and argument struct.

The change in each part:

- **The table** gets the attribute's name, and the struct the method gives, from inside `Async` and `Result`.
- **`Mcp.answer` is `async`** and awaits the tool. A route handler may already be `async`.
- **`JsonSchema.of`** writes the output schema, as it writes the input's. No second writer.

**Rejected:**

- A second attribute for structured tools. The return type says it.
- Writing a method's `swipe_get` as `swipe.get`. The rule is invisible, and a name with `_` in it can't be written.
- An `McpException` for a refusal, as in the SDK. `Result` is how PHP# gives an expected failure.

## Verification

| Check | Expected |
| --- | --- |
| `tools/list` of a tool named `swipe.get` that returns a struct | the name, and the struct's `outputSchema` |
| `tools/call` of `swipe.get` | `structuredContent`, and the same JSON as text |
| the four tools in the Problem | the awaited value, the refusal with `"isError": true`, and no `{}` |
| a tool that returns `string`, and one that returns `int` | byte for byte what they answer today |
| a call through the official TypeScript MCP client, which checks an answer against its `outputSchema` | no schema error |
| each error under `UX changes` | its text, at the method |

## Done when

1. A PHP# app lists a tool named `swipe.get` with an `outputSchema`, and `tools/call` answers it with `structuredContent`.
2. An `async` tool that reads a database answers its rows.
3. Each check above gives its expected result.

## Revisions

- 1: the first.
