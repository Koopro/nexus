import type { NextConfig } from 'next';
import path from 'node:path';

const nextConfig: NextConfig = {
  outputFileTracingRoot: path.join(process.cwd(), '../..'),
  async rewrites() {
    return [
      {
        source: '/api/:path*',
        destination: `${process.env.NEXUS_API_URL ?? 'http://localhost:3001'}/api/:path*`,
      },
    ];
  },
};
export default nextConfig;
