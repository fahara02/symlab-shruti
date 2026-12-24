# shruti-place-ai

Let an AI model decide where words go, without letting it write any.

Adapters for Claude (`anthropic`) and any OpenAI-compatible model (`openai`), including local servers such as
vLLM, llama.cpp and Ollama. The model answers with the numbers of heard words; a value nobody said is dropped and
counted. A `Fallback` hands the words to the rule placer when the model fails. Heard text goes to the model's
provider: use it only where that is allowed.

## Part of Symlab Shruti

Shruti turns speech into filled-in forms without putting words in anyone's mouth. The whole story, the
guarantees and a demo that runs in your browser: <https://github.com/fahara02/symlab-shruti>.

**Not certified, not a medical device, no claim of compliance with any standard.** Version 0.x: the interface may
still change between minor versions.

MIT licence.
