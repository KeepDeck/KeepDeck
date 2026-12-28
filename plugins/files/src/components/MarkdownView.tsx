import { createContext, useContext, useEffect, useMemo, useState } from "react";
import { Markdown, type Components } from "@keepdeck/ui-kit/Markdown";
import { getRuntime } from "../runtime";
import { documentImages } from "./documentImages";

const Images = createContext<ReturnType<typeof documentImages> | null>(null);

export function MarkdownView({ text, documentPath }: { text: string; documentPath: string }) {
  const images = useMemo(() => documentImages(getRuntime().services.fs, documentPath), [documentPath]);
  return (
    <Images value={images}>
      <Markdown text={text} className="files__md" documentImage={Image} onCopyCode={copyCode} onOpenUrl={openUrl} />
    </Images>
  );
}

const Image: Components["img"] = ({ src, alt, width, height, title }) => {
  const images = useContext(Images);
  const [data, setData] = useState<string>();
  const [failed, setFailed] = useState(false);
  const source = typeof src === "string" ? src : "";
  const remote = /^https?:\/\//i.test(source);
  useEffect(() => {
    if (!source || /^(?:[a-z][a-z0-9+.-]*:|[\\/?#\s])/i.test(source)) return;
    return images?.(source, setData);
  }, [images, source]);
  const url = remote ? source : data;
  if (!url || failed) return <>{alt}</>;
  return <img src={url} alt={alt ?? ""} width={width} height={height} title={title}
    loading="lazy" decoding="async" onError={() => setFailed(true)} />;
};

const openUrl = (url: string) => void getRuntime().services.opener.openUrl(url);
const copyCode = (text: string) => getRuntime().services.clipboard.writeText(text);
