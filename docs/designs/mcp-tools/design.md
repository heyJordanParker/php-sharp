# PHP#'s MCP server serves every tool an app has, with structured answers

The thread is #th_jrxnayyhlwak.

## Problem

Constructor's agents call 47 tools with names such as `swipe.get`. Its whole backend moves to PHP# in one switch, and the switch can't finish while PHP# can't serve those tools.

Jarvis and I ran each kind of tool on 0.24.125:

| The tool | What the agent gets today |
| --- | --- |
| returns a struct | its JSON as text, with no `outputSchema` and no `structuredContent` |
| is `async` | `{}`, and no error. The work never runs |
| returns `Result.Err` | `{"error":{"message":"a is negative"}}`, marked `"isError":false` |
| throws | HTTP 500, as when the server is down |
| takes a struct that holds itself, as a block holds blocks | `tools/list` answers HTTP 500, so the server lists no tool at all |
| takes an id, a date or a `Set` | a schema that asks for an object, where the tool reads a number, a text or a list |
| is declared in a base class | "Unknown tool" |
| needs the name `swipe.get` | nothing: a tool's name is its method's name, which can't hold a dot |

A tool that reads a database awaits it, so today no such tool answers.

Source: Constructor's request in #th_jrxnayyhlwak, and the two gaps it found in #th_jrxnayyhlwak-3pxxpj. The redesign is #th_6zsttuuik6kv.

## Sharp.Net

`sharp/composer/library/Sharp/Net` and `Sharp/JsonSchema.sharp`, with the tool table `sharp/mago` writes, `ext/sharp`, and section 29 of `docs/spec.md`.

### Capabilities

```diff
+ - A PHP# developer can give an MCP tool its own name.
+ - A PHP# developer can answer an MCP tool's call with structured content, or with a refusal.
+ - A PHP# developer can await in an MCP tool.
+ - A PHP# developer can serve a base class's MCP tools beside a class's own.
+ - A PHP# developer can get the JSON Schema of a type that holds itself.
```

### Precedent

```diff
+ - MCP tools: the official C# MCP SDK, `McpServerTool`.
```

Its `Name` is the tool's own name. Its output schema is inferred from the method's return type, a task is awaited, a base class's tools are served, and a tool that throws answers an error the agent can read.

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
public async Result<Swipe, SwipeNotFound> get(GetSwipe request)
```

What `tools/list` and `tools/call` give for each return type:

| The method returns | `outputSchema` | The answer |
| --- | --- | --- |
| a struct with fields | the struct's JSON Schema | `structuredContent`, and the same JSON as text |
| `Result<T, TError>` | what `T` gives | what `T` gives, or the error's `message` as text with `"isError": true` |
| `string` | none | the text, as today |
| any other type | none | its JSON as text, as today |

An `async` method gives what its awaited value gives.

**A tool that throws** answers `"isError": true` with the text "An error occurred invoking 'swipe.get'.", and the app's `Logger` gets the exception, as for any request.

**A class's tools** are its own and those it inherits. So an app gives an admin more tools at the same address with `class AdminTools : LibraryTools`, and passes one or the other to `routes.mcp`.

**A schema says what JSON holds.** `Json.schema<T>()`, `inputSchema` and `outputSchema` have one writer, and three of its answers change:

| Type | JSON | Schema today | Schema then |
| --- | --- | --- | --- |
| a struct backed by a value, as `UserId : int`, `Instant` or `Decimal` | `7`, `"2026-12-23T00:00:00Z"` | an object of its private fields | the backing type's |
| `Set<T>` | `[1]` | an object with no properties | an array of unique `T` |
| a type that holds itself | nested objects | throws `ArgumentException` | a `$ref` to where the type first stands, as .NET's `JsonSchemaExporter` writes |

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
error: `Tools.get` takes `SwipeId`, which JSON writes as a number, and an MCP call sends an object. Take
a struct with a `SwipeId` field.
```

A tool with no `name` keeps its method's name, so no server's tool changes its name.

**What changes for a server that runs today:** `Result.Ok` answers `T`'s JSON in place of `{"value": …}`, `Result.Err` and a throw answer an error, inherited tools appear, and the three schemas above change.

## Architecture

1. **One Precedent:** the C# MCP SDK. ASP.NET Core stays the server's.
2. **From first principles** an agent needs a tool's name, what it takes, what it gives, and whether it worked. The method's signature holds the last three.
3. **Today's Architecture supports it.** The build already writes a table of each tool's name, method, description and argument struct.

The change in each part:

- **The table** gets the attribute's name, the struct the method gives, from inside `Async` and `Result`, and inherited tools. The checker already counts those as served.
- **`Mcp.answer` is `async`,** awaits the tool, and catches what it throws. A route handler may already be `async`.
- **`JsonSchema.of`** writes the output schema too, and keeps the place of each type it is inside, for `$ref`.

**Rejected:**

- A second attribute for structured tools. The return type says it.
- Writing a method's `swipe_get` as `swipe.get`. The rule is invisible, and a name with `_` in it can't be written.
- A list of tool objects in `routes.mcp`. A base class already says which tools are shared.
- An `McpException` for a refusal, as in the SDK. `Result` is how PHP# gives an expected failure.

## Verification

| Check | Expected |
| --- | --- |
| `tools/list` of a tool named `swipe.get` that returns a struct | the name, and the struct's `outputSchema` |
| `tools/call` of `swipe.get` | `structuredContent`, and the same JSON as text |
| each tool in the Problem | its answer above, and no HTTP 500 |
| `AdminTools : LibraryTools`, then `LibraryTools` | both classes' tools, then only its own |
| `Json.schema<T>()` of each backed struct in the library, a `Set`, and a tree | JSON that `Json.encode` writes passes it |
| a tool that returns `string`, and one that returns `int` | byte for byte what they answer today |
| a call through the official TypeScript MCP client, of a tool that answers a tree with an id, an `Instant` and a `Set` in it | no schema error |
| each error under `UX changes` | its text, at the method |

## Done when

1. A PHP# app lists a tool named `swipe.get` with an `outputSchema`, and `tools/call` answers it with `structuredContent`.
2. An `async` tool that reads a database answers its rows, and one that answers blocks inside blocks lists its schema.
3. Each check above gives its expected result.

## Revisions

- 1: the first.
- 2: inherited tools, throws, types that hold themselves, and schemas that match the JSON.
