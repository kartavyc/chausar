// Each check belongs to the current engine and workspace. Unsupported operations
// and reads the current role cannot make are disabled, not missing answers.
type Check = {
  isEnabled: boolean;
  isSuccess: boolean;
  isError: boolean;
  isFetching: boolean;
  isStale: boolean;
  refetch: () => Promise<unknown>;
};

export function checkHome(checks: Check[]) {
  const active = checks.filter((q) => q.isEnabled);
  const failed = active.filter((q) => q.isError);
  return {
    ready: active.every((q) => q.isSuccess),
    refreshing: active.some((q) => q.isStale && q.isFetching),
    retrying: failed.length > 0 && failed.every((q) => q.isFetching),
    failed: failed.length > 0,
    retry() {
      for (const check of failed) if (!check.isFetching) void check.refetch();
    },
  };
}
