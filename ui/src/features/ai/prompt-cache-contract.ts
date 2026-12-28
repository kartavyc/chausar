export type CacheMode = "default" | "one_hour" | "no_request";

export type PromptCache = {
  kind: "anthropic_api" | "claude_code" | "automatic" | "unspecified";
  mode?: CacheMode | null;
  revision?: string | null;
};

export type ProviderPromptCacheOps = {
  "providers.set_prompt_cache": {
    input: { id: string; revision: string; mode: CacheMode };
    output: PromptCache;
  };
};
