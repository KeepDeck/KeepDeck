/**
 * The command grammar — deterministic locale packs over one matcher, no LLM
 * in the loop. Each pack is DATA (patterns with named groups); adding a
 * language is a new pack plus golden tests, never a code change. The parser
 * returns raw spoken fragments (workspace/agent references, the task tail);
 * fuzzy resolution against real names is the caller's job — the grammar
 * never guesses.
 */
/** The role a spoken spawn names — a lead or a peer, what a team starting
 * with the spawned agent takes. The host mints the address and refuses a
 * role the team it lands on cannot take. */
export type SpokenRole = "lead" | "peer";

export type Intent =
  /** An incomplete request is still heard so the controller can explain it. */
  | {
      kind: "spawn";
      role?: SpokenRole;
      agentType?: string;
      workspace?: string;
      /** `workspace` with the word "project" still before it, where it was
       * said: a project may be named with that word. */
      withNoun?: string;
      folder?: string;
      task?: string;
    }
  | { kind: "switch"; workspace: string; withNoun?: string }
  | { kind: "focus"; agent: string }
  | { kind: "close"; agent?: string };

interface Rule {
  pattern: RegExp;
  map(groups: Record<string, string | undefined>): Intent;
}

export interface LocalePack {
  locale: string;
  rules: Rule[];
  /** The words this pack's commands are made of — what the model is told to
   * expect so it spells them right. Kept beside the rules (a test holds every
   * rule's leading verbs to this list), never copied elsewhere. */
  vocabulary: string[];
}

/** STT decorates utterances with capitalization and trailing punctuation;
 * the grammar matches the words, not the dressing. */
export function normalize(text: string): string {
  return text
    .toLowerCase()
    .replace(/[.,!?;:"'«»„“”…]/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

/** A role word as either locale says it. */
const ROLE_WORDS: Record<string, SpokenRole> = {
  lead: "lead",
  peer: "peer",
  лид: "lead",
  лида: "lead",
  пир: "peer",
  пира: "peer",
};

/** "project" or «проект» said before a project's name, in either locale. */
const PROJECT_NOUN = /^(?:(?:the )?project|проекте?) /;

/** The project a fragment names. The noun is taken off here rather than in a
 * rule's pattern, so that it cannot move where the rest of the command
 * starts. */
function spokenProject(spoken: string): { workspace: string; withNoun?: string } {
  const name = spoken.replace(PROJECT_NOUN, "");
  return name === spoken ? { workspace: name } : { workspace: name, withNoun: spoken };
}

const switchTo = (g: Record<string, string | undefined>): Intent => ({
  kind: "switch",
  ...spokenProject(g.ws ?? ""),
});

const spawn = (g: Record<string, string | undefined>): Intent => {
  const role = ROLE_WORDS[g.role ?? g.role2 ?? ""];
  return {
    kind: "spawn",
    ...(role ? { role } : {}),
    ...(g.agentType ? { agentType: g.agentType } : {}),
    ...(g.ws ? spokenProject(g.ws) : {}),
    ...(g.folder ? { folder: g.folder } : {}),
    ...(g.task ? { task: g.task } : {}),
  };
};

export const EN: LocalePack = {
  locale: "en",
  vocabulary: [
    "create", "spawn", "start", "launch", "add", "lead", "peer", "agent", "using", "from folder", "task",
    "switch", "go", "jump", "open project", "open workspace", "focus", "select", "close", "latest",
  ],
  rules: [
    {
      pattern:
        /^(?:create|spawn|start|launch|add)(?: an?| a new| new)? (?:(?<role>lead|peer)(?: agent)?|agent)(?: using (?<agentType>\S+))?(?: (?:in|at|on) (?!(?:the )?folder )(?<ws>.+?))?(?: (?:from|in) (?:the )?folder (?<folder>.+?))?(?: (?:with(?: the)? task|and (?:tell|ask) (?:it|him|her|them) to) (?<task>.+))?$/,
      map: spawn,
    },
    {
      pattern: /^(?:switch|go|jump) to (?:workspace )?(?<ws>.+)$/,
      map: switchTo,
    },
    {
      // "open" alone is no command: one of the two nouns has to follow it.
      // "project" is left in the fragment for `spokenProject`.
      pattern: /^open (?:workspace |(?=project ))(?<ws>.+)$/,
      map: switchTo,
    },
    {
      pattern: /^(?:focus|select)(?: on)?(?: agent)? (?<agent>.+)$/,
      map: (g) => ({ kind: "focus", agent: g.agent ?? "" }),
    },
    {
      pattern: /^close(?: (?:the )?agent)?(?: (?<agent>.+))?$/,
      map: (g) => ({ kind: "close", ...(g.agent ? { agent: g.agent } : {}) }),
    },
  ],
};

export const RU: LocalePack = {
  locale: "ru",
  vocabulary: [
    "создай", "создать", "запусти", "запустить", "добавь", "добавить", "подними",
    "агента", "лида", "пира", "через", "из папки", "с задачей", "перейди", "перейти", "переключись",
    "переключиться", "открой", "открыть", "проект", "воркспейс", "фокус", "выбери", "выдели",
    "сфокусируйся", "закрой", "закрыть", "последнего",
  ],
  rules: [
    {
      pattern:
        /^(?:создай|создать|запусти|запустить|добавь|добавить|подними)(?: нового| новых)? (?:агента(?:[- ](?<role>лида|пира))?|(?<role2>лида|пира))(?: через (?<agentType>\S+))?(?: (?:в|на) (?!папк[еу] )(?<ws>.+?))?(?: (?:из папки|в папк[еу]) (?<folder>.+?))?(?: (?:с задачей|и скажи (?:ему|ей)|и попроси (?:его|её)|и пусть) (?<task>.+))?$/u,
      map: spawn,
    },
    {
      pattern:
        /^(?:перейди|перейти|переключись|переключиться|открой|открыть) (?:в|на) (?:воркспейс )?(?<ws>.+)$/u,
      map: switchTo,
    },
    {
      pattern:
        /^(?:фокус|выбери|выдели|сфокусируйся)(?: на)?(?: агент[ае]?)? (?<agent>.+)$/u,
      map: (g) => ({ kind: "focus", agent: g.agent ?? "" }),
    },
    {
      pattern: /^(?:закрой|закрыть)(?: агента?)?(?: (?<agent>.+))?$/u,
      map: (g) => ({ kind: "close", ...(g.agent ? { agent: g.agent } : {}) }),
    },
  ],
};

export const DEFAULT_PACKS: LocalePack[] = [EN, RU];

/** Every pack's command words, once each — the model's vocabulary hint. */
export function commandVocabulary(packs: LocalePack[] = DEFAULT_PACKS): string[] {
  return [...new Set(packs.flatMap((pack) => pack.vocabulary))];
}

export interface Parsed {
  intent: Intent;
  locale: string;
}

/** Parse one utterance against the packs, first match wins. Null = not a
 * command — the caller shows the transcript instead of acting on a guess. */
export function parseCommand(
  text: string,
  packs: LocalePack[] = DEFAULT_PACKS,
): Parsed | null {
  const utterance = normalize(text);
  if (!utterance) return null;
  for (const pack of packs) {
    for (const rule of pack.rules) {
      const match = utterance.match(rule.pattern);
      if (match) {
        return { intent: rule.map(match.groups ?? {}), locale: pack.locale };
      }
    }
  }
  return null;
}
