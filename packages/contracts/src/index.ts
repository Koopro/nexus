import { z } from 'zod';

export const serviceInputSchema = z.object({
  name: z.string().trim().min(1).max(120),
  description: z.string().trim().max(500).optional().default(''),
  url: z
    .string()
    .url()
    .refine((value) => /^https?:\/\//.test(value), 'URL must use HTTP or HTTPS'),
  intervalSeconds: z.number().int().min(15).max(86_400).default(60),
  failureThreshold: z.number().int().min(1).max(20).default(3),
  expectedStatus: z.number().int().min(100).max(599).default(200),
  enabled: z.boolean().default(true),
});

export type ServiceInput = z.infer<typeof serviceInputSchema>;

export const acknowledgementSchema = z.object({
  actor: z.string().trim().min(1).max(100).default('local-operator'),
  note: z.string().trim().max(500).optional(),
});

export type ApiError = { error: { code: string; message: string; details?: unknown } };
