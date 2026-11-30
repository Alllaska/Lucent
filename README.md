# WinGlass

Dock flottant de widgets qui remplace la barre des tâches de Windows 10/11 (x64).

[Soutenir le projet sur Ko-fi](https://ko-fi.com/ayoubyone)

![La barre WinGlass en bas de l'écran](docs/winglass-dock.png)

Applications épinglées et ouvertes, recherche intégrée, musique, agenda, usage IA, système, volume et horloge dans une seule barre.

![Widgets : recherche, musique, agenda, usage IA, processeur, volume, horloge](docs/winglass-widgets.png)

## Installer

Télécharge `WinGlass_<version>_x64-setup.exe` dans la dernière [release](https://github.com/Ayoub-Yone/WinGlass/releases/latest).
L'application n'est pas signée : à l'avertissement SmartScreen, clique sur **Informations complémentaires**, puis **Exécuter quand même**.

Systèmes pris en charge (x64) :

- **Windows 11** et **Windows 10** : toutes les fonctions. Le verre liquide en direct demande Windows 10 version 2004 ou plus récent ; avant, le dock garde une surface givrée.
- **Windows 8.1** : expérimental, pas encore testé sur un vrai PC. Le dock démarre avec la surface givrée. Il faut le runtime WebView2 (version 109, la dernière pour Windows 8.1) et la mise à jour Universal C Runtime (KB2999226).

### Vérifier le téléchargement

Les notes de chaque release donnent l'empreinte SHA-256 des installateurs. Pour comparer :

```powershell
Get-FileHash .\WinGlass_*_x64-setup.exe -Algorithm SHA256
```

## Bon à savoir

- **Ctrl + Alt + Shift + R** restaure la barre des tâches de Windows à tout moment (aussi : clic droit sur le dock › « Restaurer et quitter »).
- **Masquer automatiquement le dock** (Paramètres › Dock) : la barre se cache quand le curseur s'éloigne et revient au bord bas de n'importe quel écran.
- Mises à jour automatiques : l'application vérifie les nouvelles versions sur GitHub Releases (aucune autre donnée envoyée).
- Aucune télémétrie. Les données restent dans `%APPDATA%\winglass`.

## Compiler depuis les sources

Prérequis : Windows 10/11 x64, Node 20+, Rust stable (MSVC), WebView2.

```bash
npm ci
npm run build                       # vérification TypeScript + bundle
cd src-tauri && cargo test --lib    # tests du backend
cd .. && npm run tauri build        # installeurs NSIS + MSI dans <target>/release/bundle/
npm run tauri dev                   # lancer en développement
```

Profil release standard (`opt-level = "z"`, LTO thin, symboles retirés), sans packer ni option d'éditeur de liens exotique. L'exécutable embarque un manifeste Windows : `asInvoker` (jamais de droits administrateur) et versions de Windows prises en charge.

Stack : Tauri v2 (Rust, `windows` crate), React 19, TypeScript, Tailwind CSS v4, WebGL2.

## Transparence pour les antivirus

Un installateur NSIS non signé est parfois signalé par une ou deux heuristiques antivirus (faux positif). Voici les API système sensibles que WinGlass utilise, et pourquoi :

| API | Pourquoi | Quand |
|---|---|---|
| Duplication du bureau DXGI + `WDA_EXCLUDEFROMCAPTURE` | Le verre liquide montre ce qui se trouve derrière le dock. Les images restent en mémoire, jamais enregistrées ni envoyées. | Thème verre liquide ou Paramètres ouverts, Windows 10 2004+ |
| `SetWinEventHook` (hors processus) | Savoir quelle fenêtre passe au premier plan : cacher le dock devant un jeu en plein écran. | Toujours |
| `SetWindowsHookEx(WH_MOUSE_LL)`, lecture seule | Repérer un clic sur le bouton Réduire pour l'animation de fenêtre. | Seulement si les animations de fenêtre sont activées |
| `SendInput` | Ctrl+V pour recoller un élément du presse-papiers, touches multimédia, touche Windows. | Sur un clic de l'utilisateur |
| `AddClipboardFormatListener` | Historique du presse-papiers. Les copies des gestionnaires de mots de passe sont ignorées. | Seulement avec le widget Presse-papiers |
| Registre `NotifyIconSettings` / `TrayNotify\IconStreams` | Lister les icônes cachées de la zone de notification. | Ouverture du chevron ^ |
| SetupAPI, `DeviceIoControl` (numéro de disque), `CM_Request_Device_EjectW` | Lister les clés et disques USB, « Retirer le périphérique en toute sécurité ». Rien n'est forcé : un lecteur utilisé est refusé. | Seulement avec le widget Éjecter USB |

WinGlass ne lit ni n'écrit jamais la mémoire d'un autre processus, n'injecte aucun code et ne crée aucun thread distant. Réseau : GitHub Releases (mises à jour) et les services que tu configures (météo Open-Meteo par défaut). Aucune télémétrie.

## Politique de signature du code

Les installateurs sont normalement compilés par GitHub Actions à partir de ce dépôt public (`.github/workflows/release.yml`). Quand un installateur est recompilé hors de ce workflow, les notes de la release donnent le commit source et l'empreinte SHA-256 de chaque fichier.
Les mises à jour automatiques sont signées avec une clé dédiée. Seul le mainteneur, Ayoub-Yone, approuve les versions publiées.
WinGlass ne collecte aucune donnée personnelle.
