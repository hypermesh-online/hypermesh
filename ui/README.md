# HyperMesh UI

Dashboard for monitoring and managing the HyperMesh ecosystem. Built with React, TypeScript, and Vite.

**Status**: In Development (0 of 65 tracked features working) | 199 files | ~27,200 lines | 7 test files

## Tech Stack

- **Framework**: React 19 + TypeScript
- **Build**: Vite
- **Routing**: React Router
- **Styling**: Tailwind CSS v4
- **Components**: Radix UI primitives, Lucide React icons
- **Data**: TanStack React Query
- **Charts**: Custom SVG-based visualizations (Line, Bar, Pie, Area, Gauge, Sparkline); no page renders them yet
- **Testing**: Vitest (unit) + Playwright (E2E)
- **Documentation**: Storybook (25 story files; the `@storybook/react-vite` framework named in `.storybook/main.ts` is not in `package.json` yet)

## Features

### In Development
- Accessibility: keyboard navigation, ARIA labels, screen-reader-only text (`LiveRegion` is defined but no page mounts it; no passing accessibility run on this branch)
- React Router page routing with sidebar navigation (mounted in `App.tsx`; no routing test recorded on this branch)
- Dashboard home with ecosystem overview
- Module pages: STOQ, TrustChain, Catalog, Caesar, NGauge, HyperMesh
- TrustChain management (certificates, security, Proof of State, node config)
- Asset management views (creation form, advanced management)
- API status monitoring and performance dashboards
- Header search box (catalog search only)
- Caesar wallet, transaction and rewards views
- NGauge analytics pages
- Native desktop shell (Tauri: Linux/macOS/Windows), see `../desktop/`
- First-run setup wizard pages (privacy mode, identity, public network, foundation grant)
- E2E test suite (Playwright)
- Component unit tests (Vitest)

The pages above render and call typed hooks, but nothing in this repository answers their `/api/v1/*` requests yet: the Gateway forwards them as HTTP/3 to services that answer none of those paths. Ten components still show hard-coded, generated or fallback figures (TrustChain Overview, Metrics and Network; HyperMesh Resources and Advanced; STOQ overview; NGauge Marketplace).

### Planned
- Live STOQ WebSocket data connections
- Real-time metrics streaming
- Multi-node cluster topology visualization
- Proxy and NAT address management

## Development

```bash
cd ui/frontend

# Install dependencies
npm install

# Start development server
npm run dev

# Run unit tests
npm run test

# Run E2E tests
npm run test:e2e

# Build for production
npm run build

# Start Storybook
npm run storybook
```

## Project Structure

```
ui/frontend/
    |- components/
    |   |- ui/           # Reusable primitives (Radix-based)
    |   |- modules/      # Feature pages (TrustChain, STOQ, Caesar, etc.)
    |   '- ui/charts/    # Data visualization components
    |- src/
    |   '- test/         # Unit test files
    |- tests/
    |   '- e2e/          # Playwright E2E specs
    |- App.tsx           # Root component with routing
    |- main.tsx          # Entry point
    '- index.css         # Tailwind styles
```

## License

Business Source License 1.1
