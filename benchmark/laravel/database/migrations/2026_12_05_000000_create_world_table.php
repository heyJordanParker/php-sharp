<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('world', function (Blueprint $table) {
            $table->id();
            $table->integer('randomNumber');
        });
        foreach (array_chunk(range(1, 10000), 500) as $ids) {
            DB::table('world')->insert(array_map(fn ($id) => ['id' => $id, 'randomNumber' => random_int(1, 10000)], $ids));
        }
    }
};
