--TEST--
mago compile refuses a change to an object an awaited call returned from a field it keeps it in
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

public class Page
{
    public Page(private CachedUsers users) {}

    public async void rename(string id, string name)
    {
        const user = await this.users.find(id);
        user.rename(name);
        await this.users.save(user);
    }
}
SHARP;

$more = [
    'app/CachedUsers.sharp' => <<<'SHARP'
namespace App;

public final class CachedUsers
{
    private Map<string, User> loaded = [:];

    public async User find(string id)
    {
        if (this.loaded.get(id) is User known) {
            return known;
        }
        const user = new User(id);
        this.loaded.set(id, user);

        return user;
    }

    public async void save(User user) {}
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

$root = async_project('a-change-to-an-object-another-object-kee', $source, $more);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
`user.rename(name)` changes the User `this.users.find` returned on line 9, and `CachedUsers.find` keeps it in `this.loaded`, so another call can hold the same User. Ask `find` for a copy, or return it `readonly`.
