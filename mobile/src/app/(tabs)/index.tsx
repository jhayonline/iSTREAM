import { useQuery } from "@tanstack/react-query";
import { RefreshControl, ScrollView, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { Hero } from "@/components/hero";
import { Rail } from "@/components/poster";
import { Loading, Notice } from "@/components/state";
import { heroTitles, homeSections, tmdbTrending } from "@/lib/api";
import { useServerUrl } from "@/lib/server";
import { colors, space } from "@/theme";

export default function HomeScreen() {
  const insets = useSafeAreaInsets();
  const server = useServerUrl();
  const hero = useQuery({ queryKey: ["hero", server], queryFn: heroTitles });
  const sections = useQuery({ queryKey: ["home", server], queryFn: homeSections });
  const trending = useQuery({ queryKey: ["tmdb-trending", server], queryFn: tmdbTrending });

  const refresh = () => {
    hero.refetch();
    sections.refetch();
    trending.refetch();
  };
  const nothing = !hero.data?.length && !sections.data?.length && !trending.data?.length;
  const waiting = hero.isPending || sections.isPending;
  const failure = sections.error ?? hero.error;

  return (
    <ScrollView
      style={{ flex: 1, backgroundColor: colors.ink }}
      contentContainerStyle={{ paddingBottom: space.xxl, gap: space.xl }}
      refreshControl={
        <RefreshControl refreshing={sections.isRefetching} onRefresh={refresh} tintColor={colors.accent} />
      }
    >
      {hero.data?.length ? <Hero titles={hero.data} topInset={insets.top} /> : <View style={{ height: insets.top }} />}
      {nothing && waiting ? <Loading label="Loading the catalogue" /> : null}
      {nothing && !waiting ? (
        <Notice
          title={failure ? "Couldn't load the catalogue" : "Nothing to show yet"}
          detail={failure ? failure.message : "The server answered, but sent no titles."}
          action="Try again"
          onAction={refresh}
        />
      ) : null}
      {trending.data?.length ? <Rail heading="Trending this week" titles={trending.data} /> : null}
      {sections.data?.map((section) => <Rail key={section.title} heading={section.title} titles={section.items} />)}
    </ScrollView>
  );
}
