import type { PluginProjects, ProjectRef } from "@keepdeck/plugin-api";
import type { Project } from "../domain/deck";
import { projectInstanceOf } from "../domain/projectInstance";

/**
 * The owner of plugins' private per-project directories on this side: it
 * hands one out (`ctx.projects.dir`) only for a project the deck holds.
 * Which directories a plugin was handed — write roots it holds on their
 * strength — is kept natively, in its grant, by the same call; they go with
 * their project when the lifecycle forgets it.
 *
 * A directory is handed out only for a project the deck holds under the
 * exact lifetime the ref names: a stale ref cannot make a directory a later
 * project with the same id would inherit.
 */
export interface PluginProjectDirs {
  /** `ctx.projects` for one plugin. */
  forPlugin(pluginId: string): PluginProjects;
}

export interface PluginProjectDirsDeps {
  projects(): readonly Project[];
  create(pluginId: string, projectId: string): Promise<string>;
}

export function createPluginProjectDirs(deps: PluginProjectDirsDeps): PluginProjectDirs {
  function live(ref: ProjectRef): Project | undefined {
    const instance = projectInstanceOf(ref.instance);
    return deps.projects().find((project) => project.id === ref.id && project.instance === instance);
  }

  return {
    forPlugin(pluginId) {
      return {
        async dir(ref) {
          const project = live(ref);
          if (!project) throw new Error(`project "${ref.id}" is gone`);
          return deps.create(pluginId, project.id);
        },
      };
    },
  };
}
