# shruti-server

The heart of a Shruti server, with no transport tied in.

A hub runs dictations for several clients at once: a speaker and any number of viewers, each allowed only what
its role allows, checked on every message. Clients resume from the last event they saw; events go to a journal
first (in memory by default, files if you choose), with expiry enforced even after a crash, and a crashed server
rebuilds every dictation exactly. Any transport hooks in through a session; a contract suite proves it behaves.

## Part of Symlab Shruti

Shruti turns speech into filled-in forms without putting words in anyone's mouth. The whole story, the
guarantees and a demo that runs in your browser: <https://github.com/fahara02/symlab-shruti>.

**Not certified, not a medical device, no claim of compliance with any standard.** Version 0.x: the interface may
still change between minor versions.

MIT licence.
