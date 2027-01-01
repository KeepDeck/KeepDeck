import { createContext } from "react";
import type { GitProjectWorktrees, GitResult } from "@keepdeck/plugin-api";
import type { projectDirectories } from "./navigationModel";

export const ProjectWorktreesContext = createContext<GitResult<GitProjectWorktrees> | undefined>(undefined);

export function ProjectWorktrees({ repositories, unavailable, failed }: {
  repositories: ReturnType<typeof projectDirectories>["repositories"];
  unavailable: string[];
  failed: boolean;
}) {
  if (!repositories.length && !unavailable.length && !failed) return null;
  return (
    <section className="kdg-project-worktrees" aria-label="Other repositories">
      <h3>Other repositories</h3>
      {repositories.map(repository => (
        <div key={repository.source}>
          <h4 title={repository.source}><bdi>{repository.name}</bdi></h4>
          <ul>
            {repository.worktrees.map(tree => (
              <li key={tree.path}>
                <bdi title={tree.path}>{tree.path}</bdi>
                <bdi>{tree.detail}</bdi>
              </li>
            ))}
          </ul>
        </div>
      ))}
      {unavailable.map(source => (
        <p key={source} role="status">Couldn’t read worktrees in <bdi>{source}</bdi>.</p>
      ))}
      {failed && <p role="status">Couldn’t read project worktrees. Refresh to retry.</p>}
    </section>
  );
}
