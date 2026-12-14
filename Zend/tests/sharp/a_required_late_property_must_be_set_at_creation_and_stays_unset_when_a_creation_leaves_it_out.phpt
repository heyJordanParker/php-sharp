--TEST--
A required late property is set where the object is created, a creation that leaves it out is a compile error, and a read before its first write raises the late error
--FILE--
<?php
require __DIR__ . '/Container.inc';

$entities = [
    'app/Data/User.sharp' => <<<'SHARP'
        namespace App.Data;

        public class User
        {
            public User(public string email { get; set; }) { }

            public late int id { get; private set; }
        }
        SHARP,
    'app/Data/Post.sharp' => <<<'SHARP'
        namespace App.Data;

        public class Post
        {
            public Post(public string title { get; set; }) { }

            public required late User author { get; set; }
        }
        SHARP,
];
$creator = fn (string $body) => [
    'app/Data/Creator.sharp' => <<<SHARP
        namespace App.Data;

        public class Creator
        {
            $body
        }
        SHARP,
];

$root = container_project('required-late-ok', $entities + $creator('public Post make(User user) => new Post(title: "t") { author: user };'));
$user = new App\Data\User('a@example.com');
$post = (new App\Data\Creator())->make($user);
echo $post->title, ' ', $post->author->email, "\n";
$bare = (new ReflectionClass(App\Data\Post::class))->newInstance('t');
try {
    $bare->author;
} catch (Error $e) {
    echo get_class($e), ': ', $e->getMessage(), "\n";
}
remove_project($root);

try {
    compile_project('required-late-missing', CONTAINER_APP + $entities + $creator('public Post make() => new Post(title: "t");') + install_library('vendor') + [
        'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
    ]);
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (preg_grep('/must set/', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('~^\S+:\d+:\d+:\s*~', '', $line), "\n";
    }
}
remove_project(sys_get_temp_dir() . '/sharp-test-required-late-missing-' . getmypid());
?>
--EXPECT--
t a@example.com
Error: App.Data.Post.author is read before its first write.
error - missing-required-property: `new Post` must set `author`.
