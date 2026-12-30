/**
 * Test repositories own their Git policies. Keep their local configuration
 * visible, including any filters under test, without the runner's Git LFS
 * installation or command-line overrides inherited through the environment.
 * @param {NodeJS.ProcessEnv} env
 */
export function gitTestEnv(env) {
  const isolated = { ...env };
  for (const key of Object.keys(isolated)) {
    if (key === "GIT_CONFIG" || key.startsWith("GIT_CONFIG_")) delete isolated[key];
  }
  return { ...isolated, GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: "/dev/null" };
}
