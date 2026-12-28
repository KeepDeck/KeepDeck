import { Markdown } from "@keepdeck/ui-kit/Markdown";
import { getRuntime } from "../runtime";

export function MarkdownView({ text }: { text: string }) {
  return <Markdown text={text} className="files__md" onCopyCode={copyCode} onOpenUrl={openUrl} />;
}

const openUrl = (url: string) => void getRuntime().services.opener.openUrl(url);
const copyCode = (text: string) => getRuntime().services.clipboard.writeText(text);
