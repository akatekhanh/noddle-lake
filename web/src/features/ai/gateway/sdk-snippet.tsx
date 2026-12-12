"use client";

import { useState } from "react";
import { Card, Select } from "@/components/kit";
import { openAiBaseUrl } from "@/lib/gateway/ai-gateway";
import { useAiGatewayUrl } from "../queries";

// How to call the gateway's OpenAI-compatible surface from an SDK. The token
// is a placeholder: the console never shows a real key or token here.

export const TOKEN_PLACEHOLDER = "<your-token>";

type Language = "python" | "typescript" | "curl";

export function sdkSnippet(language: Language, baseUrl: string, model: string): string {
  switch (language) {
    case "python":
      return [
        "from openai import OpenAI",
        "",
        `client = OpenAI(base_url="${baseUrl}", api_key="${TOKEN_PLACEHOLDER}")`,
        "answer = client.chat.completions.create(",
        `    model="${model}",  # the serving endpoint's name`,
        '    messages=[{"role": "user", "content": "Hello"}],',
        ")",
        "print(answer.choices[0].message.content)",
      ].join("\n");
    case "typescript":
      return [
        'import OpenAI from "openai";',
        "",
        `const client = new OpenAI({ baseURL: "${baseUrl}", apiKey: "${TOKEN_PLACEHOLDER}" });`,
        "const answer = await client.chat.completions.create({",
        `  model: "${model}", // the serving endpoint's name`,
        '  messages: [{ role: "user", content: "Hello" }],',
        "});",
        "console.log(answer.choices[0].message.content);",
      ].join("\n");
    case "curl":
      return [
        `curl ${baseUrl}/chat/completions \\`,
        `  -H "Authorization: Bearer ${TOKEN_PLACEHOLDER}" \\`,
        '  -H "Content-Type: application/json" \\',
        `  -d '{"model": "${model}", "messages": [{"role": "user", "content": "Hello"}]}'`,
      ].join("\n");
  }
}

const LANGUAGES: { value: Language; label: string }[] = [
  { value: "python", label: "Python (openai)" },
  { value: "typescript", label: "TypeScript (openai)" },
  { value: "curl", label: "curl" },
];

export function SdkSnippet({ endpoint }: { endpoint?: string }) {
  const [language, setLanguage] = useState<Language>("python");
  const baseUrl = openAiBaseUrl(useAiGatewayUrl());
  return (
    <Card
      title="Call it from code"
      description="OpenAI SDKs work by changing the base URL; the model is the serving endpoint's name. Use a token issued to you or a service principal - never a provider key."
      actions={<Select size="sm" aria-label="Language" className="w-44" value={language} onValueChange={(v) => setLanguage(v as Language)} options={LANGUAGES} />}
    >
      <div className="flex flex-col gap-2">
        <p className="text-xs text-foreground">
          Base URL <span className="font-mono break-all text-ink">{baseUrl}</span>
        </p>
        <pre aria-label="SDK example" className="overflow-x-auto rounded-md bg-subtle p-3 font-mono text-xs leading-5 text-foreground">
          {sdkSnippet(language, baseUrl, endpoint ?? "my-endpoint")}
        </pre>
        <p className="text-xs text-muted">Calls need CAN_QUERY on the endpoint and count against its rate limits.</p>
      </div>
    </Card>
  );
}
