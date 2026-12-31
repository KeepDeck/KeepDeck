const paths = {
  stash: "M2.5 9v4h11V9M2.5 9h3l1 2h3l1-2h3M8 2v5M6 5.5l2 2 2-2",
  fetch: "M8 2v2M8 6v2M8 9.5v3M4.5 9.5 8 13l3.5-3.5",
  pull: "M8 2v9M4 7.5l4 4 4-4M3 14h10",
  push: "M8 14V5M4 8.5l4-4 4 4M3 2h10",
  refresh: "M13 8a5 5 0 1 1-1.6-3.7M13 2v3h-3",
};

/** A header action's face: its short name over its icon. */
export function ToolbarFace({ name, icon }: { name: string; icon: keyof typeof paths }) {
  return <>
    <span>{name}</span>
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3"
      strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={paths[icon]} />
    </svg>
  </>;
}
