/**
 * Two sample clips for a visitor without a microphone. They are synthesized, not recorded: made offline with Piper
 * (voices en_US-ljspeech-medium, from the public-domain LJ Speech corpus, and en_US-libritts_r-medium, from the
 * LibriTTS-R corpus under CC BY 4.0) by tools/make-samples.sh, and served by this site. They are played into the
 * capture exactly as a microphone would be, so the model, the engine and the card see a voice.
 */
export const samples = [
  {
    id: "maya",
    title: "Maya",
    said: "My name is Maya. … My wish is a calm year, with more time for the people I love.",
    url: "./samples/maya.mp3",
  },
  {
    id: "leo",
    title: "Leo",
    said: "Hi, I'm Leo. … I wish for long walks, good books, and fewer late nights.",
    url: "./samples/leo.mp3",
  },
];
