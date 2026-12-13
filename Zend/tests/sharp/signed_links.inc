<?php

require __DIR__ . '/program.inc';

// The files of a project whose web front serves /files/{id} under SignedLinks.required, and a console program that
// prints what its `body` method writes. The module binds a FakeClock, which the program advances.
function signed_links_project(string $name, string $probe): string
{
    return program_project($name, 'vendor', [
        'app/Module.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.SignedLinks;
import Sharp.Testing.FakeClock;
import Sharp.Time.Clock;
import Sharp.Time.Instant;

module
{
    singleton FakeClock = new FakeClock(new Instant(1_800_000_000));
    singleton Clock(FakeClock clock) = clock;
    singleton SignedLinks(Clock clock) = new SignedLinks(clock);
}

SHARP,
        'app/Pages/Routes/FileRoute.sharp' => <<<'SHARP'
namespace App.Pages.Routes;

public struct FileRoute
{
    public FileRoute(
        public int id { get; },
        public string? note { get; } = null,
    ) {}
}

SHARP,
        'app/Pages/Paths.sharp' => <<<'SHARP'
namespace App.Pages;

import App.Pages.Routes.FileRoute;
import Sharp.Net.RoutePath;

public static class Paths
{
    public static RoutePath<FileRoute> file => new RoutePath<FileRoute>("/files/{id}");
}

SHARP,
        'app/Web.sharp' => <<<'SHARP'
namespace App;

import App.Pages.Paths;
import App.Pages.Routes.FileRoute;
import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.Routes;
import Sharp.Net.SignedLinks;

public class Web
{
    public Web(private SignedLinks links) {}

    public void main(HttpContext context)
    {
        new Routes(context).group("/files", this.links.required, (Routes files) => files.get(
            Paths.file,
            (HttpContext c, FileRoute route) => HttpResponse.text(`file ${route.id} ${route.note ?? "-"}`),
        ));
    }
}

SHARP,
        'app/Console/Probe.sharp' => $probe,
    ]);
}
