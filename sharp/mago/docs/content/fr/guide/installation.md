+++
title = "Installation"
description = "Installer Mago via le script shell, un téléchargement manuel ou Composer."
nav_order = 20
nav_section = "Guide"
+++
# Installation

Mago est livré sous forme de binaire statique unique. Choisissez la méthode d'installation qui convient à votre environnement.

## Script shell (macOS, Linux)

La voie recommandée sur macOS et Linux. Le script détecte votre plateforme, récupère l'archive de release correspondante et dépose le binaire dans votre PATH.

Avec `curl` :

```sh
curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/heyJordanParker/php-sharp/master/sharp/mago/scripts/install.sh | bash
```

Avec `wget` :

```sh
wget -qO- https://raw.githubusercontent.com/heyJordanParker/php-sharp/master/sharp/mago/scripts/install.sh | bash
```

### Épingler une version spécifique

```sh
curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/heyJordanParker/php-sharp/master/sharp/mago/scripts/install.sh | bash -s -- --version=1.2.3
```

La même syntaxe fonctionne avec `wget`.

### Vérifier le téléchargement

Le script vérifie l'archive contre le SHA-256 du fichier `mago-<version>-sha256sums.txt` de la release avant de la décompresser. Aucun drapeau requis, et pas de `gh`.

Pour faire de cette vérification une exigence énoncée de votre script, passez `--always-verify`. Le script s'interrompt avant de toucher votre PATH si ni `sha256sum` ni `shasum` n'est installé, ou si le SHA-256 ne correspond pas.

```sh
curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/heyJordanParker/php-sharp/master/sharp/mago/scripts/install.sh | bash -s -- --always-verify
```

Pour désactiver entièrement, passez `--no-verify`. Les deux drapeaux sont mutuellement exclusifs.

## Téléchargement manuel

La voie recommandée sur Windows et un bon repli sur tout système sans `bash`.

1. Ouvrez la [page des releases](https://github.com/heyJordanParker/php-sharp/releases).
2. Téléchargez l'archive correspondant à votre système d'exploitation. Le nom suit `mago-<version>-<target>.tar.gz`.
3. Extrayez l'archive et placez le binaire quelque part dans votre PATH.

Si vous gardez l'archive, vous pouvez la vérifier vous-même avant l'extraction.

```sh
VERSION=1.2.3
TARGET=x86_64-unknown-linux-gnu  # adjust for your platform
ASSET=mago-${VERSION}-${TARGET}.tar.gz

gh release download "v$VERSION" --repo heyJordanParker/php-sharp --pattern "$ASSET" --pattern "mago-${VERSION}-sha256sums.txt"
grep " $ASSET\$" "mago-${VERSION}-sha256sums.txt" | sha256sum --check

tar -xzf "$ASSET"
sudo mv "mago-${VERSION}-${TARGET}/mago" /usr/local/bin/
```

Une vérification réussie affiche le nom de l'archive et `OK`.

Le SHA-256 est celui de l'archive, pas du binaire extrait. Si vous n'avez gardé que le binaire, vous ne pouvez pas le vérifier directement. Re-téléchargez l'archive, vérifiez-la, et comparez le `sha256sum` du binaire interne à celui déjà sur votre système.

## Gestionnaires de paquets

### Composer

Pour les projets PHP :

```sh
composer require --dev "heyjordanparker/mago-sharp:^0.8"
```

Un projet PHP# requiert lui aussi le paquet avec `--dev`. Son étape de build lance `vendor/bin/sharp publish`, puis `composer install --no-dev` retire le paquet.

Le paquet Composer est un fin wrapper. Le premier appel à `vendor/bin/mago` télécharge le binaire pré-construit correspondant depuis la release GitHub et le met en cache. Les appels suivants réutilisent le cache et ne font aucune requête réseau. Chaque version du paquet contient le SHA-256 de chaque archive construite par sa release, et le wrapper refuse de décompresser un téléchargement dont le SHA-256 diffère : la version que vous requérez épingle le binaire exact.

Si la limite de taux anonyme de GitHub bloque le premier téléchargement (fréquent sur les runners CI partagés), définissez `GITHUB_TOKEN` ou `GH_TOKEN` pour cette invocation. Dans GitHub Actions, le jeton n'est pas exporté automatiquement, donc passez-le explicitement :

```yaml
- run: vendor/bin/mago lint
  env:
    GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}
```

## Vérification des releases en détail

Chaque release publie `mago-<version>-sha256sums.txt`, le SHA-256 de chaque archive construite par la release (tarball par plateforme, tarball source et zip source). Le run de la release vérifie chaque archive contre ce fichier avant de publier, et le script d'installation et `mago self-update` vérifient l'archive qu'ils téléchargent contre lui avant d'extraire quoi que ce soit.

Le script shell choisit l'un de deux modes selon les drapeaux que vous passez.

| Mode | Drapeau | Comportement |
| :--- | :--- | :--- |
| `auto` | aucun | Vérifie la somme de contrôle SHA-256 de la release. |
| `always` | `--always-verify` | La même vérification, énoncée comme exigence : l'absence de `sha256sum` et de `shasum`, ou une correspondance échouée, interrompt l'installation. |
| `never` | `--no-verify` | Saute la vérification. |

Si la vérification échoue, le script copie l'archive non vérifiée dans votre répertoire de travail courant sous `<file>.unverified.tar.gz` (afin qu'elle survive au nettoyage du répertoire temp et que vous puissiez l'inspecter), affiche une erreur en rouge et quitte avant l'extraction. Rien n'atteint votre PATH.

### Épingler le script d'installation

L'URL du script ci-dessus sert [`sharp/mago/scripts/install.sh`](https://github.com/heyJordanParker/php-sharp/blob/master/sharp/mago/scripts/install.sh) depuis la branche `master`. Les futures révisions sont prises automatiquement, ce qui est pratique mais signifie aussi que les futurs changements du script arrivent sans préavis.

Pour une hygiène de chaîne d'approvisionnement plus stricte, épinglez le script à un commit spécifique que vous avez relu :

```sh
COMMIT=cd4cf4dfdbc72bd028ad26d11bcc815a49e27e9a  # replace with a commit you have read
curl --proto '=https' --tlsv1.2 -sSf \
  "https://raw.githubusercontent.com/heyJordanParker/php-sharp/${COMMIT}/sharp/mago/scripts/install.sh" \
  | bash -s -- --always-verify
```

GitHub ne réécrit pas les fichiers à un SHA donné, donc les octets que vous avez relus sont les octets que vous exécutez. Mettre l'épinglage à jour est un acte délibéré : relisez le nouveau commit, puis bumpez `COMMIT`.

## Vérifier l'installation

```sh
mago --version
```

Si cela affiche une version, vous êtes prêt à [exécuter Mago contre votre code](/guide/getting-started/).
