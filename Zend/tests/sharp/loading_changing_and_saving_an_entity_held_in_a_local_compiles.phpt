--TEST--
mago compile accepts a method that loads an entity, changes it and saves it, since the local holds the only reference
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

public class Page
{
    public Page(private Users users) {}

    public async void rename(string id, string name)
    {
        const user = await this.users.find(id);
        user.rename(name);
        await this.users.save(user);
    }
}
SHARP;

$more = [
    'app/Users.sharp' => <<<'SHARP'
namespace App;

public interface Users
{
    async User find(string id);

    async void save(User user);
}
SHARP,
    'app/User.sharp' => <<<'SHARP'
namespace App;

public final class User
{
    public User(public string id { get; }, private string name = "") {}

    public void rename(string name)
    {
        if (name != this.name) {
            this.name = name;
        }
    }
}
SHARP,
];

$root = async_project('loading-changing-and-saving-an-entity-he', $source, $more);
echo count(async_errors($root)), " errors\n";
remove_project($root);
?>
--EXPECT--
0 errors
