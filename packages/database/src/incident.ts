export type IncidentEvent = 'opened' | 'resolved' | undefined;

export function healthTransition(input: {
  status: 'healthy' | 'unhealthy';
  previousFailures: number;
  failureThreshold: number;
  hasOpenIncident: boolean;
}): { consecutiveFailures: number; event: IncidentEvent } {
  if (input.status === 'healthy') {
    return { consecutiveFailures: 0, event: input.hasOpenIncident ? 'resolved' : undefined };
  }
  const consecutiveFailures = input.previousFailures + 1;
  return {
    consecutiveFailures,
    event:
      consecutiveFailures >= input.failureThreshold && !input.hasOpenIncident
        ? 'opened'
        : undefined,
  };
}
