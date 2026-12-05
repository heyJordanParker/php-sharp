<?php

use App\Models\World;
use Illuminate\Support\Facades\Route;

Route::get('/plaintext', fn () => response('Hello, World!', 200, ['Content-Type' => 'text/plain']));
Route::get('/json', fn () => response()->json(['message' => 'Hello, World!']));
Route::get('/db', fn () => response()->json(World::find(random_int(1, 10000))));
