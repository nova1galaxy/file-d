# FileD

**FileD** est un utilitaire Windows **gratuit et open-source** d'analyse et de nettoyage de disque, assisté par une **IA locale (via Ollama)**.

---

## Pourquoi ce projet ?

Faire de la place sur un disque avec l'explorateur de fichiers Windows classique est vite pénible : on passe son temps à ouvrir des dossiers au hasard pour deviner ce qui prend de la place. Des outils comme WinDirStat montrent bien quels fichiers ou dossiers sont lourds, mais dès qu'on tombe sur un élément qu'on ne connaît pas, on préfère ne pas y toucher de peur de casser quelque chose.

L'idée de **FileD** est simple : **allier la clarté d'un analyseur d'espace disque à l'aide d'une IA locale** capable d'expliquer à quoi correspondent les fichiers/dossiers et de proposer des pistes de nettoyage, le tout dans une interface simple, efficace et 100 % gratuite.

> **Transparence :** Ce projet est développé sur mon temps libre en tant qu'étudiant en L3 Informatique, et il est **vibecodé avec Gemini** (itérations rapides guidées par l'IA, tests et ajustements en continu).

---

## Plateformes supportées

* **Windows 64 bits** : supporté actuellement (avec élévation des privilèges administrateur / UAC pour limiter les erreurs d'accès sur `C:\`).
* **Linux & macOS** : non supportés pour le moment, mais un portage est prévu pour la suite.

---

## Installation

### 1. Installer FileD
Rends-toi dans l'onglet **[Releases](https://github.com/nova1galaxy/file-d/releases)** et télécharge :
* **`Setup-FileD-0.1.0.exe`** (recommandé) : installateur Windows classique.
* **`FileD.exe`** : version portable autonome (Windows 64 bits).

> **Droits administrateur :** au lancement, Windows affiche une demande d'élévation (UAC). C'est normal : cela permet de scanner correctement les dossiers système et de réduire fortement le nombre d'erreurs « accès refusé ».

### 2. Installer Ollama et un modèle d'IA local (requis pour l'onglet Audit IA)
FileD ne contient pas de modèle d'IA embarqué et n'envoie aucune donnée sur un serveur distant : il fonctionne avec **Ollama** sur ta machine.

1. Télécharge et installe Ollama depuis le site officiel : **[ollama.com/download](https://ollama.com/download)**.
2. Ouvre un terminal (PowerShell ou Invite de commandes) et télécharge le modèle de ton choix parmi la bibliothèque **[ollama.com/library](https://ollama.com/library)** :
   ```powershell
   ollama pull qwen3:14b
   ```
   *(À titre d'exemple, j'utilise **`qwen3:14b`**, mais le bon modèle dépend surtout de la RAM et de la carte graphique de ton PC : un modèle plus léger comme `qwen3:4b` ou `qwen3:8b` tournera beaucoup mieux sur une configuration modeste.)*
3. Vérifie que le serveur Ollama tourne en tâche de fond (par défaut sur `http://localhost:11434`).
4. Pour un guide de prise en main complet d'Ollama, tu peux consulter la documentation officielle : **[github.com/ollama/ollama](https://github.com/ollama/ollama#quickstart)**.

---

## Configuration

Dans FileD, clique sur l'icône **Paramètres** (roue dentée) pour ajuster :
* **Thème** : clair ou sombre.
* **URL Ollama** : laisse l'adresse locale par défaut (`http://localhost:11434`) sauf si tu héberges Ollama ailleurs.
* **Dossier des modèles** (si tu stockes tes modèles à un emplacement personnalisé).

Dans l'onglet **Audit IA**, tu peux ensuite rafraîchir la liste des modèles détectés et sélectionner celui que tu veux utiliser.

---

## Utilisation

1. **Choisis un lecteur ou un dossier** (ex. `C:\`) et lance le **scan**.
2. Explore les résultats via les 3 vues classiques : **Dossiers**, **Extensions** et **Gros fichiers**.
3. Passe sur l'onglet **Audit IA** :
   * Règle ton **objectif d'espace à libérer** avec le curseur.
   * Sélectionne ton modèle Ollama et lance l'analyse.
   * Coche les éléments (ou des catégories entières) que tu souhaites nettoyer tout en suivant l'avancement sur le graphique donut.
   * Tu peux **redimensionner** la séparation entre la liste et le graphique selon la taille de ta fenêtre.
4. Clique sur le bouton rouge **Supprimer** :
   * Une fenêtre de résumé s'ouvre avec la liste et la taille totale des éléments cochés.
   * Choisis entre **Déplacer vers la corbeille** (plus sûr) et **Supprimer définitivement** (irréversible).
   * Valide la dernière confirmation.
   * Les vues **Dossiers**, **Extensions** et **Gros fichiers** se mettent automatiquement à jour sans réinitialiser l'audit IA en cours.

---

## Contribuer

Les contributions sont les bienvenues ! La branche `main` est protégée :

1. **Fork** ce dépôt (ou crée une branche dédiée si tu as accès au dépôt).
2. Crée une branche pour ta modification :
   ```bash
   git checkout -b ma-fonctionnalite
   ```
3. Commit tes changements et pousse ta branche.
4. Ouvre une **Pull Request** vers `main` en expliquant clairement ce que tu as modifié : je la relirai et la validerai avant fusion.

---

## Crédits

Voir le fichier [`CREDITS.md`](CREDITS.md) pour l'attribution des icônes et des outils utilisés.
