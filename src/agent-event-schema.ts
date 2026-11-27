import { z } from "zod";

const searchResultSchema = z.looseObject({
  id: z.number().optional(),
  title: z.string(),
  url: z.string(),
  snippet: z.string().optional(),
  date: z.string().nullish(),
  last_updated: z.string().nullish(),
  source: z.string().optional(),
});

const fetchedPageSchema = z.looseObject({
  title: z.string(),
  url: z.string(),
  snippet: z.string().optional(),
});

const outputItemSchema = z.looseObject({ type: z.string(), id: z.string().nullish() });

export const messageItemSchema = z.looseObject({
  content: z
    .array(
      z.looseObject({
        type: z.string(),
        text: z.string().optional(),
        annotations: z
          .array(z.looseObject({ url: z.string().optional(), title: z.string().optional() }))
          .nullish(),
      }),
    )
    .nullish(),
});

export const searchResultsItemSchema = z.looseObject({
  queries: z.array(z.string()).nullish(),
  results: z.array(searchResultSchema).nullish(),
});

export const fetchResultsItemSchema = z.looseObject({
  contents: z.array(fetchedPageSchema).nullish(),
});

const usageSchema = z.looseObject({
  input_tokens: z.number(),
  output_tokens: z.number(),
  input_tokens_details: z
    .looseObject({
      cached_tokens: z.number().optional(),
      cache_creation_input_tokens: z.number().optional(),
      cache_read_input_tokens: z.number().optional(),
    })
    .nullish(),
  output_tokens_details: z.looseObject({ reasoning_tokens: z.number().optional() }).nullish(),
  tool_calls_details: z
    .record(z.string(), z.looseObject({ invocation: z.number().optional() }))
    .nullish(),
  cost: z
    .looseObject({
      currency: z.string().optional(),
      input_cost: z.number().optional(),
      output_cost: z.number().optional(),
      total_cost: z.number().optional(),
      cache_creation_cost: z.number().nullish(),
      cache_read_cost: z.number().nullish(),
      tool_calls_cost: z.number().nullish(),
    })
    .nullish(),
});

export const eventSchema = z.looseObject({
  type: z.string(),
  sequence_number: z.number().nullish(),
  response: z
    .looseObject({
      output: z.array(outputItemSchema),
      usage: usageSchema.nullish(),
      incomplete_details: z.looseObject({ reason: z.string() }).nullish(),
    })
    .nullish(),
  item: outputItemSchema.nullish(),
  output_index: z.number().nullish(),
  item_id: z.string().nullish(),
  content_index: z.number().nullish(),
  delta: z.string().nullish(),
  text: z.string().nullish(),
  thought: z.string().nullish(),
  queries: z.array(z.string()).nullish(),
  results: z.array(searchResultSchema).nullish(),
  contents: z.array(fetchedPageSchema).nullish(),
  error: z.looseObject({ message: z.string() }).nullish(),
});

export type OutputItem = z.infer<typeof outputItemSchema>;
export type SearchResult = z.infer<typeof searchResultSchema>;
export type FetchedPage = z.infer<typeof fetchedPageSchema>;
export type Usage = z.infer<typeof usageSchema>;
