/**
 * Two sample clips for a visitor without a microphone. They are synthesized, not recorded: made offline with Piper
 * (voice en_US-libritts_r-medium, speakers 300 and 50, trained on the LibriTTS-R corpus under CC BY 4.0) by
 * tools/make-samples.sh, and served by this site. They are played into the
 * capture exactly as a microphone would be, so the model, the engine and the card see a voice.
 */
export const samples = [
  {
    id: "anna",
    title: "Anna",
    said: "My name is Anna. … My wish is a calm year, with more time for the people I love.",
    url: "./samples/anna.mp3",
  },
  {
    id: "tom",
    title: "Tom",
    said: "My name is Tom. … I wish for long walks, good books, and fewer late nights.",
    url: "./samples/tom.mp3",
  },
];
