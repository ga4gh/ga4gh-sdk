"""List the service types and services of a GA4GH Service Registry.

Run from ``python/`` after installing the bindings::

    python examples/registry_list.py https://registry.example.org/ga4gh/registry/v1 --type tes
"""

import argparse

from ga4gh_sdk import Configuration, ServiceRegistry


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("api_root", help="Service Registry API root, including /ga4gh/registry/v1")
    parser.add_argument("--type", dest="artifact", help="Only list services of this type artifact, such as tes")
    args = parser.parse_args()

    registry = ServiceRegistry(Configuration(args.api_root))
    types = registry.list_service_types()
    print("Types:", ", ".join(f"{t['group']}:{t['artifact']}:{t['version']}" for t in types))
    for service in registry.list_services(artifact=args.artifact):
        print(service.id, service.artifact, service.url)


if __name__ == "__main__":
    main()
