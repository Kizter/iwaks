# My extensions

Extensions for [Iwaks](https://github.com/Kizter/iwaks). In Iwaks, open **Repo**
and add:

```
github.com/YOU/REPO
```

## My Music

Say here what it finds, where that comes from and under which licence.

## Working on it

Needs Node.js 22.2 or newer, and nothing to install.

```
npm test                                  # contacts nothing
npm run try -- my-music search "a song"   # contacts the real service
npm run try -- my-music resolve "an id"
npm run pack                              # writes the .iwx files and registry.json
```

The guide is in the Iwaks repo:
[Make an extension](https://github.com/Kizter/iwaks/blob/main/docs/extensions.md).
