/** The small part of a remark tree needed for document images. Only HTML
 * nodes are candidates. Code, escaped tags and ordinary prose remain text. */
interface Node {
  type: string;
  children?: Node[];
  value?: string;
  url?: string;
  alt?: string;
  data?: { hName?: string; hProperties?: Record<string, string | number> };
}

const OPEN = /^<div\s+align\s*=\s*(?:"center"|'center'|center)\s*>$/i;
const CLOSE = /^<\/div\s*>$/i;

function dimension(value: string | undefined) {
  return value && /^\d{1,4}$/.test(value) && Number(value) > 0 ? Number(value) : undefined;
}

/** Read the entire tag or leave it literal. Never create a DOM fragment:
 * even an inert HTML document can start fetching an image. */
function image(tag: string): Node | undefined {
  const values = new Map<string, string>();
  const attribute = /\s+(src|alt|width|height)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'<>!=]+))/iy;
  let at = 4;
  while (at < tag.length) {
    attribute.lastIndex = at;
    const match = attribute.exec(tag);
    if (!match) break;
    const name = match[1].toLowerCase();
    if (values.has(name)) return;
    values.set(name, match[2] ?? match[3] ?? match[4]);
    at = attribute.lastIndex;
  }
  if (!/^\s*\/?>$/.test(tag.slice(at))) return;
  const src = values.get("src");
  if (!src) return;
  const width = dimension(values.get("width"));
  const height = dimension(values.get("height"));
  const hProperties = { ...(width && { width }), ...(height && { height }) };
  // HTML must not introduce network requests to documents that previously
  // displayed the tag literally. Markdown's own http(s) images are separate.
  const url = /^https?:/i.test(src) ? "" : src;
  return { type: "image", url, alt: values.get("alt") ?? "", data: { hProperties: { ...hProperties, src: url } } };
}

/** A single HTML block can hold several tags, including the whole wrapper.
 * Accept only a sequence of the supported tags separated by whitespace. */
function tags(node: Node): Node[] {
  const value = node.value ?? "";
  const tag = /\s*(<\/?div\b[^<>]*>|<img\b(?:[^"'<>]|"[^"]*"|'[^']*')*>)/iy;
  const parts: Node[] = [];
  while (tag.lastIndex < value.length) {
    const start = tag.lastIndex;
    const match = tag.exec(value);
    if (!match) return value.slice(start).trim() ? [node] : parts;
    const raw = match[1];
    if (OPEN.test(raw) || CLOSE.test(raw)) {
      parts.push({ type: "html", value: raw });
    } else {
      const picture = /^<img\s/i.test(raw) && image(raw);
      if (!picture) return [node];
      parts.push(picture);
    }
  }
  return parts;
}

export function documentImages() {
  function visit(parent: Node) {
    if (!parent.children) return;
    const children: Node[] = [];
    let open = -1;
    for (const child of parent.children) {
      // Preserve the parsed relative URL before the HTML bridge encodes it.
      if (child.type === "image" && child.url) {
        child.data = { hProperties: { src: child.url } };
      }
      if (child.type !== "html") {
        visit(child);
        children.push(child);
        continue;
      }
      for (const node of tags(child)) {
        if (node.type === "html" && OPEN.test(node.value ?? "")) {
          open = children.length;
        } else if (node.type === "html" && open >= 0 && CLOSE.test(node.value ?? "")) {
          const content = children.splice(open + 1);
          children[open] = {
            type: "centered",
            data: { hName: parent.type === "paragraph" ? "span" : "div", hProperties: { className: "kd-md-center" } },
            children: content,
          };
          open = -1;
          continue;
        }
        children.push(node);
      }
    }
    parent.children = children;
  }
  return visit;
}
