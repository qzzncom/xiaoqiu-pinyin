"""Offline MLX relevance scoring. Only local files and a private pipe, no HTTP."""
import os
import sys
import json
from pathlib import Path
os.environ.update(HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1",
                  HF_HUB_DISABLE_TELEMETRY="1", TOKENIZERS_PARALLELISM="false")
import mlx.core as mx
from mlx_lm.utils import load_model
from tokenizers import Tokenizer

folder = Path(sys.argv[1])
assert folder.is_absolute() and (folder / "model.safetensors").is_file()
tokenizer = Tokenizer.from_file(str(folder / "tokenizer.json"))
model, _ = load_model(folder)
mx.set_cache_limit(32 * 1024**2)
def encode(text):
    return tokenizer.encode(text, add_special_tokens=False).ids
head = encode('<|im_start|>system\nJudge whether the Document meets the requirements based on the Query and the Instruct provided. Note that the answer can only be "yes" or "no".<|im_end|>\n<|im_start|>user\n')
tail = encode('<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n')
yes, no = tokenizer.token_to_id("yes"), tokenizer.token_to_id("no")
def score(query, doc):
    text = ("<Instruct>: Given a passage of Chinese text, find the sentence that is most consistent with its meaning.\n"
            f"<Query>: {query}\n<Document>: {doc}")
    ids = head + encode(text) + tail
    hidden = model.model(mx.array([ids]))
    logits = model.model.embed_tokens.as_linear(hidden[:, -1, :])
    return (logits[0, yes].astype(mx.float32)-logits[0, no].astype(mx.float32)).item()

for row in sys.stdin:
    try:
        request = json.loads(row)
        assert len(request) <= 12
        result = [[score(q, w) for w in pair] for q, pair in request]
        print(json.dumps(result, allow_nan=False), flush=True)
    except Exception:
        print('[]', flush=True)
