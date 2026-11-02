'use client';

import Link from 'next/link';
import { usePathname } from 'next/navigation';

const sections = [
  { href: '/', label: 'Overview' },
  { href: '/incidents', label: 'Incidents' },
  { href: '/services', label: 'Services' },
  { href: '/topology', label: 'Topology' },
  { href: '/infrastructure', label: 'Hosts & Docker' },
  { href: '/network', label: 'Network' },
  { href: '/backups', label: 'Backups' },
  { href: '/notifications', label: 'Notifications' },
  { href: '/settings', label: 'Settings' },
];

export default function Navigation() {
  const pathname = usePathname();
  return (
    <nav className="side-nav" aria-label="Primary">
      <Link className="brand" href="/">
        NEXUS
      </Link>
      <ul>
        {sections.map(({ href, label }) => {
          const active = href === '/' ? pathname === '/' : pathname.startsWith(href);
          return (
            <li key={href}>
              <Link href={href} aria-current={active ? 'page' : undefined}>
                {label}
              </Link>
            </li>
          );
        })}
      </ul>
    </nav>
  );
}
