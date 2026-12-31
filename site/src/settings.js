/** The engine's settings for the lab: English, the New Year card, and the recognisers chosen. */
import { engineLayout, english } from "./layouts.js";

/**
 * The engine's settings for a list of recogniser names.
 * @param {{recognisers: string[], secondHearing: boolean, liveWords: boolean}} choice
 */
export function settingsFor({ recognisers, secondHearing, liveWords }) {
  return {
    language: "en",
    languages: [
      {
        code: "en",
        scripts: ["latin"],
        decisive: english.decisive,
        phantoms: english.phantoms,
        numberJoiners: english.numberJoiners,
        commands: english.commands,
      },
    ],
    recognisers: recognisers.map((name) => ({ name, answerBudgetMs: 45_000 })),
    layout: engineLayout(),
    secondHearing,
    liveWords,
    limits: { partMsMax: 15_000, partBudgetMs: 90_000, liveBudgetMs: 8_000, placeBudgetMs: 5_000 },
  };
}
