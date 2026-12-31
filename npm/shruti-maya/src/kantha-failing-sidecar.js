// A Kantha sidecar that fails at once, every time it is started: the hub's supervisor restarts it
// with a growing pause and answers every part `Unavailable` at once, so the speakers come from
// the host's labels and the recogniser's own turns alone, and nothing waits for the sidecar.
process.exit(3);
