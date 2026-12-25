# What PHP# has today, and what a page in the browser does with it

## The server, `Sharp.Net`

```text
RoutePath and links          the same declaration, also for a page's call
get, post, put, patch,       CHANGES: the handler takes the route's struct only, and gives a
delete, map                  page, a value or an HttpResponse
fallback                     the same
Route groups and filters     the same, in front of a page's calls too
Reading a value, the 400     the same types and constructors, also in the browser
HttpResponse.html(view)      only for a page with another status. A handler gives the view itself
HttpResponse.json(value)     only for a value with another status. A handler gives the value itself
Form.parse                   GONE from handlers: the route's struct holds the form's fields
Sign-in, roles, policies     the same: a filter, or a service that reads the visitor
Bearer tokens                the same, for a script or a mobile app
Antiforgery                  the same: a form post carries the token, JSON needs none
Sessions, cookies            the same: what the server keeps for a visitor
Rate limits, tenants, CORS   the same: filters and services
Signed links                 the same
MCP tools                    the same: [McpTool] on a method that a page also calls
```

## The rest of the library

```text
Module.sharp                 the same bindings. scoped is a request on the server, and an
                             open tab in the browser
Effects                      the same check decides what may run in the browser
Clock, Random, Console       run in the browser
Database, Files, Http,       run on the server only, so a page that runs in the browser
Mail, Secret                 reaches them through a method that a route maps
Json                         what a page's call sends and gets
async, await                 the same
Events and `on`              the same, on the server. @on... is an event of the browser
TestServer                   the same: one answer to one request
```

## Attributes

A page uses one attribute, `[Parameter]`, which every view uses today. This design adds none.

```text
Sharp             [Key] [Tag] [DynamicallyAccessed]
Sharp.Text        [View], which the compiler writes. [Parameter] is the view's own
Sharp.Encoding    [Description]
Sharp.Net         [McpTool]
Sharp.System      [Argument]
Sharp.Testing     [Test]
Sharp.Jobs        [AutomaticRetry] [UniqueFor]
Sharp.Interop     [Export] [Import]
Sharp.Data        [Table] [Key] [PrimaryKey] [Column] [Index] [MaxLength] [ForeignKey]
                  [InverseProperty] [OnDelete] [Snapshot]
```

SvelteKit marks nothing either: a file's name says what it is. Here the route says it.

## What is new, and why nothing today does it

```text
A handler with a typed answer  today it gives an HttpResponse, so a page can't call it by name
@on...                       a compile error today, kept for this
@bind                        an input can't write a field
@attach                      a script finds an element only by its id
@key                         a list has no way to say which row is which
@await, loading, catch       a view can't wait for a value
@attributes                  a component can't pass on what it doesn't take
<form @onsubmit>             a form can only post and load a page
TestBrowser                  no test can click
sharp add component, icon    `sharp add` adds packages only
app/Web.css                  no stylesheet is built
```
