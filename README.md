# Atlas Engine, check snapshot

A copy of the source of Atlas Engine, published only so that its checks run on hosted machines. It is written by a script and replaced by the next snapshot; changes made here are lost. The design documents are not part of it, so some links in the code lead nowhere.

The licence is [LICENSE.md](LICENSE.md): the source can be read, and Atlas itself may not be redistributed. Third-party parts: [docs/THIRD-PARTY-LICENCES.md](docs/THIRD-PARTY-LICENCES.md).

The machines keep only compiled third-party crates between runs, never those of Atlas.

A run named `release` builds a test version of the engine for its author. Its files are deleted when they have been fetched, after one day at the latest; the licence above applies to them.
