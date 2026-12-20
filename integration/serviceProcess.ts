/** Signal zero checks existence without sending a signal. Only ESRCH
 * confirms exit. A permission error must not make a cleanup check pass. */
export function alive(pid: number): boolean {
  if (!Number.isSafeInteger(pid) || pid <= 1) throw new Error("Missing service PID");
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    if (error instanceof Error && "code" in error && error.code === "ESRCH") return false;
    throw error;
  }
}
