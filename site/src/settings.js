/** The engine's settings for the lab: English, one of the three layouts, and the recognisers chosen. */
import { engineLayout, english } from "./layouts.js";

/**
 * The engine's settings for a layout and a list of recogniser names.
 * @param {{layout: object, recognisers: string[], secondHearing: boolean, liveWords: boolean}} choice
 */
export function settingsFor({ layout, recognisers, secondHearing, liveWords }) {
  return {
    language: "en",
    languages: [
      {
        code: "en",
        scripts: ["latin"],
        decisive: english.decisive,
        equivalents: english.equivalents,
        phantoms: english.phantoms,
        numberWords: english.numberWords,
        numberJoiners: english.numberJoiners,
        units: english.units,
        commands: english.commands,
        patterns: english.patterns,
      },
    ],
    recognisers: recognisers.map((name) => ({ name, answerBudgetMs: 45_000 })),
    layout: engineLayout(layout),
    secondHearing,
    liveWords,
    limits: { partMsMax: 15_000, partBudgetMs: 90_000, liveBudgetMs: 8_000, placeBudgetMs: 5_000 },
  };
}

